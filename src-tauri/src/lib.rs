// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::Manager;

pub mod agent;
pub mod commands;
pub mod db;
pub mod deeplink;
pub mod device_broker;
pub mod e2e;
pub mod models;
pub mod policy;
pub mod registry;
pub mod signing;
pub mod smartcard;
pub mod tool_data;
pub mod tool_info;
pub mod trust;

// ── Managed state ─────────────────────────────────────────────────────────────

/// App data directory — stable, injectable into commands without AppHandle.
pub struct AppDataDir(pub PathBuf);

/// What a currently-open tool window is allowed to do, snapshotted by
/// `open_tool_window` at launch. The protocol handler reads this on every
/// request — no DB round-trip, and no way for an approval changed mid-session
/// to disagree with the CSP the window was already served.
#[derive(Clone)]
pub struct ActiveTool {
    /// Version directory the tool's files are served from.
    pub dir: PathBuf,
    /// Pre-computed Content-Security-Policy for this window.
    pub csp: String,
    /// User-approved capabilities. Authoritative for device-broker requests.
    pub approvals: Vec<models::DetectedCapability>,
}

/// Map from tool_id → the window's launch-time grant.
pub struct ActiveToolPaths(pub Mutex<HashMap<String, ActiveTool>>);

// CSP is no longer a global constant — it is computed per-tool in runner.rs
// based on the user's approved capabilities and stored in ActiveToolPaths alongside
// the version directory. The protocol handler reads the stored CSP on each request.

/// Reserved path prefix on every tool origin. Requests under it are answered
/// by the device broker instead of the file server, so `__sanctum/` is not a
/// usable directory name inside a tool.
pub const BRIDGE_PREFIX: &str = "__sanctum/v1/";

// ── Custom protocol handler ───────────────────────────────────────────────────

fn serve_tool_file(
    app: &tauri::AppHandle,
    webview_label: &str,
    uri: &str,
) -> tauri::http::Response<Vec<u8>> {
    // Derive tool_id from webview label: "tool-{tool_id}"
    let tool_id = match webview_label.strip_prefix("tool-") {
        Some(id) if !id.is_empty() => id,
        _ => return error_response(403, "Forbidden: invalid tool label"),
    };

    // Parse the request path from the URI (scheme://host/path)
    let path_str = if let Some(after_scheme) = uri.split("://").nth(1) {
        // after_scheme = "tool-{id}/path/to/file"
        let without_host = after_scheme
            .split_once('/')
            .map(|x| x.1)
            .unwrap_or("index.html");
        // Strip query/fragment
        without_host
            .split('?')
            .next()
            .unwrap_or("")
            .split('#')
            .next()
            .unwrap_or("")
    } else {
        "index.html"
    };

    let relative = if path_str.is_empty() || path_str == "/" {
        "index.html"
    } else {
        path_str
    };

    // While Sanctum exports, imports or erases this tool's data, its hidden window on the
    // tool's origin gets Sanctum's own page and nothing else (src/tool_data.rs).
    if let Some(response) = app
        .state::<tool_data::ToolDataState>()
        .respond(tool_id, relative, uri)
    {
        return response;
    }

    // Look up the launch-time grant for this tool
    let state = app.state::<ActiveToolPaths>();
    let active = {
        let map = state.0.lock().unwrap();
        match map.get(tool_id) {
            Some(entry) => entry.clone(),
            None => return error_response(404, "Tool not loaded"),
        }
    };
    let (version_dir, csp) = (active.dir.clone(), active.csp.clone());

    // Device-broker endpoints live under a reserved prefix on the tool's own
    // origin. Routing them here — before any filesystem lookup — means a tool
    // cannot shadow them with a file of the same name, and means the caller's
    // identity is the webview label the runtime gave us rather than anything
    // the page could set.
    if let Some(op) = relative
        .trim_start_matches('/')
        .strip_prefix(BRIDGE_PREFIX)
        .filter(|op| !op.is_empty())
    {
        return smartcard::serve_bridge(app, tool_id, &active.approvals, op, uri);
    }

    // Resolve the request path purely in memory — no canonicalize(), no filesystem
    // access. normalize_within() walks components onto a stack and pops on `..`;
    // if the stack underflows the path would escape version_dir → 403.
    let resolved = match normalize_within(&version_dir, relative) {
        Ok(p) => p,
        Err(_) => return error_response(403, "Path traversal denied"),
    };

    let content = match std::fs::read(&resolved) {
        Ok(c) => c,
        Err(_) => return error_response(404, "Not found"),
    };

    let mime = mime_guess::from_path(&resolved)
        .first_or_text_plain()
        .to_string();

    tauri::http::Response::builder()
        .status(200)
        .header("Content-Type", mime)
        .header("Content-Security-Policy", csp)
        .header("X-Content-Type-Options", "nosniff")
        .header("X-Frame-Options", "DENY")
        // Prevent the host UI from framing tool windows
        .header("X-Sanctum-Origin", "tool")
        .body(content)
        .expect("valid response")
}

/// Resolve `relative` against `base` without any filesystem access.
///
/// Algorithm: walk components onto a stack; pop on `..`; error if the stack
/// would underflow (path escapes `base`); error on any absolute component.
/// By construction the returned path always starts with `base`.
///
/// This replaces the previous hybrid of an immediate `ParentDir` reject +
/// a `Path::canonicalize()` fallback. `canonicalize()` requires the target to
/// exist on disk, so it silently skipped validation for missing files. The old
/// component check also incorrectly rejected legitimate `foo/../bar` paths
/// (no practical impact since tool dirs are flat, but semantically wrong).
fn normalize_within(base: &std::path::Path, relative: &str) -> Result<PathBuf, &'static str> {
    use std::path::Component;

    let mut stack: Vec<std::ffi::OsString> = Vec::new();

    for component in std::path::Path::new(relative).components() {
        match component {
            Component::Normal(seg) => stack.push(seg.to_os_string()),
            Component::CurDir => {} // "." — no-op
            Component::ParentDir => {
                // ".." — pop one level. Empty stack means we'd escape base.
                if stack.pop().is_none() {
                    return Err("traversal: path escapes tool version directory");
                }
            }
            // Leading "/" or a Windows drive prefix — always reject.
            Component::RootDir | Component::Prefix(_) => {
                return Err("traversal: absolute path in relative position");
            }
        }
    }

    let mut resolved = base.to_path_buf();
    for seg in &stack {
        resolved.push(seg);
    }

    // Invariant: by construction resolved always starts with base.
    // If this fires there is a bug in this function — treat as a security defect.
    debug_assert!(
        resolved.starts_with(base),
        "normalize_within: invariant violated — resolved path escaped base"
    );

    Ok(resolved)
}

fn error_response(status: u16, msg: &str) -> tauri::http::Response<Vec<u8>> {
    tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(msg.as_bytes().to_vec())
        .expect("valid error response")
}

// ── App entry point ───────────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first. A second launch (how Windows and Linux deliver a sanctum:// link)
        // passes its arguments to this process and exits. The "deep-link" feature of the
        // plugin forwards the link itself to the deep-link handler set up below; the callback
        // here also covers arguments the plugin does not recognise, and brings the window up.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            deeplink::handle_args(app, &args);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        // Updater is registered for Rust-side use only. No capability file
        // grants `updater:*`, so its IPC commands are unreachable from any
        // webview — the host UI goes through commands::updater instead.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(ActiveToolPaths(Mutex::new(HashMap::new())))
        .manage(smartcard::SmartcardState::new())
        .manage(deeplink::PendingLink::default())
        .manage(tool_data::ToolDataState::default())
        // Register sanctum-tool:// custom protocol.
        //
        // Storage isolation: each tool is served from a distinct host
        // (sanctum-tool://tool-{id}/) which is a distinct web origin.
        // localStorage, IndexedDB, cookies, service workers, and cache
        // are all scoped to origin by WebKit/WebView2/WebKitGTK, so two
        // tools can never see each other's storage — no extra configuration
        // required. This is verified at the browser-security-model level.
        //
        // We verified isolation by writing key "test" in tool-A's localStorage,
        // then confirming tool-B (different tool_id → different origin) returns
        // undefined for that key. See acceptance criterion 4 in README.
        .register_asynchronous_uri_scheme_protocol("sanctum-tool", |ctx, request, responder| {
            let label = ctx.webview_label().to_string();
            let app = ctx.app_handle().clone();
            let uri = request.uri().to_string();
            std::thread::spawn(move || {
                let response = serve_tool_file(&app, &label, &uri);
                responder.respond(response);
            });
        })
        .invoke_handler(tauri::generate_handler![
            commands::ingest::ingest_html,
            commands::ingest::ingest_from_clipboard,
            commands::ingest::ingest_from_path,
            commands::bundle::ingest_bundle_from_path,
            commands::bundle::get_provenance,
            policy::get_policy_status,
            trust::get_trust_anchors,
            registry::commands::list_registries,
            registry::commands::add_registry,
            registry::commands::refresh_registry,
            registry::commands::check_registries,
            registry::commands::registry_notices,
            registry::commands::remove_registry,
            registry::commands::registry_catalogue,
            registry::commands::registry_app_detail,
            registry::commands::install_from_registry,
            registry::commands::install_all_from_registry,
            deeplink::take_pending_link,
            agent::commands::agent_setup,
            agent::commands::agent_set_enabled,
            agent::commands::agent_account,
            agent::commands::agent_sign_in,
            agent::commands::agent_cancel_sign_in,
            agent::commands::agent_sign_out,
            agent::commands::agent_delete_data,
            agent::commands::agent_open_create_window,
            agent::commands::agent_chat_start,
            agent::commands::agent_chat_send,
            agent::commands::agent_scan_draft,
            agent::commands::agent_add_draft,
            agent::commands::agent_preview_draft,
            agent::commands::agent_draft_history,
            agent::commands::agent_restore_draft,
            agent::commands::agent_get_instructions,
            agent::commands::agent_set_instructions,
            agent::commands::agent_chat_stop,
            agent::commands::agent_chat_close,
            commands::library::list_tools,
            commands::library::get_tool,
            commands::library::update_metadata,
            commands::versioning::create_version,
            commands::versioning::compute_checksum,
            commands::versioning::rollback_version,
            commands::scan::scan_capabilities,
            commands::scan::capabilities_for_manifest,
            commands::runner::open_tool_window,
            commands::approvals::update_approvals,
            commands::library::delete_tool,
            commands::tool_data::tool_data_supported,
            commands::tool_data::export_tool_data,
            commands::tool_data::preview_tool_data_import,
            commands::tool_data::import_tool_data,
            commands::ingest::update_tool_from_clipboard,
            commands::ingest::update_tool_from_path,
            commands::updater::check_for_update,
            commands::updater::install_update,
        ])
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("cannot determine app data dir");
            std::fs::create_dir_all(&data_dir).expect("cannot create app data dir");

            // Ensure tools directory exists
            std::fs::create_dir_all(data_dir.join("tools")).expect("cannot create tools dir");

            let pool = tauri::async_runtime::block_on(db::create_pool(&data_dir))
                .expect("cannot open SQLite database");
            tauri::async_runtime::block_on(db::run_migrations(&pool))
                .expect("database migration failed");

            // Registries: network only on user action. A failure to set up TLS disables the
            // feature, not the app.
            app.manage(registry::commands::RegistryState {
                client: registry::client::RegistryClient::production(pool.clone()),
            });
            app.manage(db::DbState(pool));
            // The agent: nothing is downloaded or started until the person asks
            // (docs/create-app-plan.md).
            let transport = registry::fetch::ReqwestTransport::new()
                .map(|t| std::sync::Arc::new(t) as std::sync::Arc<dyn registry::fetch::Transport>);
            app.manage(agent::commands::AgentState::new(
                &data_dir,
                env!("CARGO_PKG_VERSION"),
                agent::install::release_here(),
                transport,
            ));
            app.manage(AppDataDir(data_dir));
            // The end-to-end suite's remote control. Development builds only (src/e2e.rs).
            e2e::start(app.handle());

            // sanctum:// links: validated and shown in a confirmation, never acted on here.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let handle = app.handle().clone();
                app.deep_link().on_open_url(move |event| {
                    let urls: Vec<String> = event.urls().iter().map(|u| u.to_string()).collect();
                    deeplink::handle_args(&handle, &urls);
                });
                // Windows and Linux start the app with the link as an argument.
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    let urls: Vec<String> = urls.iter().map(|u| u.to_string()).collect();
                    deeplink::handle_args(app.handle(), &urls);
                }
                // Development builds are not installed, so nothing has registered the scheme.
                // Release builds never write that registration themselves.
                #[cfg(all(debug_assertions, any(target_os = "linux", windows)))]
                let _ = app.deep_link().register_all();
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error building Sanctum")
        .run(|app, event| {
            // Stop the agent process with the app, so none is left behind.
            if let tauri::RunEvent::Exit = event {
                if let Some(agent) = app.try_state::<agent::commands::AgentState>() {
                    tauri::async_runtime::block_on(agent.shutdown());
                }
            }
        });
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::normalize_within;
    use std::path::PathBuf;

    fn base() -> PathBuf {
        // Use a fixed synthetic path — normalize_within never touches the FS.
        PathBuf::from("/data/tools/abc123/versions/deadbeef00")
    }

    // ── Valid paths ───────────────────────────────────────────────────────────

    #[test]
    fn plain_file_resolves() {
        let p = normalize_within(&base(), "index.html").unwrap();
        assert_eq!(p, base().join("index.html"));
    }

    #[test]
    fn current_dir_prefix_ignored() {
        let p = normalize_within(&base(), "./index.html").unwrap();
        assert_eq!(p, base().join("index.html"));
    }

    #[test]
    fn nested_file_resolves() {
        let p = normalize_within(&base(), "assets/images/logo.png").unwrap();
        assert_eq!(p, base().join("assets/images/logo.png"));
    }

    #[test]
    fn parent_within_subdir_resolves() {
        // "foo/../bar" normalises to "bar" — stays inside base, valid.
        let p = normalize_within(&base(), "foo/../bar.txt").unwrap();
        assert_eq!(p, base().join("bar.txt"));
    }

    #[test]
    fn empty_relative_resolves_to_base() {
        let p = normalize_within(&base(), "").unwrap();
        assert_eq!(p, base());
    }

    // ── Traversal attempts — must all be rejected ─────────────────────────────

    #[test]
    fn traversal_double_dot_rejected() {
        assert!(
            normalize_within(&base(), "../../etc/passwd").is_err(),
            "../../etc/passwd must be rejected"
        );
    }

    #[test]
    fn traversal_single_dot_dot_rejected() {
        assert!(
            normalize_within(&base(), "../sibling-version/secret.html").is_err(),
            "../sibling-version/secret.html must be rejected"
        );
    }

    #[test]
    fn traversal_escape_after_subdir_rejected() {
        // Descend into "foo" then escape twice — net result would be above base.
        assert!(
            normalize_within(&base(), "foo/../../etc/passwd").is_err(),
            "foo/../../etc/passwd must be rejected"
        );
    }

    #[test]
    fn traversal_absolute_path_rejected() {
        assert!(
            normalize_within(&base(), "/etc/passwd").is_err(),
            "/etc/passwd must be rejected"
        );
    }

    #[test]
    fn traversal_deep_escape_rejected() {
        assert!(
            normalize_within(&base(), "a/b/c/../../../../../../../etc/passwd").is_err(),
            "deep escape must be rejected"
        );
    }

    #[test]
    fn traversal_dot_dot_only_rejected() {
        assert!(
            normalize_within(&base(), "..").is_err(),
            "bare .. must be rejected"
        );
    }

    // ── Command permissions ───────────────────────────────────────────────────

    #[test]
    fn every_command_is_declared_for_the_permission_check() {
        // A command left out of build.rs is refused in every window, and a build.rs without
        // the list turns the check off for local origins, tool windows included.
        let lib = include_str!("lib.rs");
        let build = include_str!("../build.rs");
        let start = lib.find("generate_handler![").expect("handler present");
        let block = &lib[start..start + lib[start..].find(']').expect("closing bracket")];
        let mut handler: Vec<String> = block
            .lines()
            .filter_map(|l| l.trim().strip_suffix(','))
            .filter_map(|path| path.rsplit("::").next())
            .map(str::to_owned)
            .collect();
        let mut declared: Vec<String> = build
            .lines()
            .filter_map(|l| l.trim().strip_prefix('"')?.strip_suffix("\","))
            .map(str::to_owned)
            .collect();
        handler.sort();
        declared.sort();
        assert!(handler.len() > 40, "parsed too few commands: {handler:?}");
        assert_eq!(handler, declared);
        assert!(build.contains(".app_manifest("));
    }

    #[test]
    fn tool_windows_are_granted_nothing() {
        let tool: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/tool-default.json")).unwrap();
        assert_eq!(tool["windows"], serde_json::json!(["tool-*"]));
        assert_eq!(tool["permissions"], serde_json::json!([]));
        // No other capability may reach a tool window or a remote page.
        for other in [
            include_str!("../capabilities/main.json"),
            include_str!("../capabilities/create.json"),
        ] {
            let v: serde_json::Value = serde_json::from_str(other).unwrap();
            for w in v["windows"].as_array().unwrap() {
                assert!(
                    !w.as_str().unwrap().starts_with("tool"),
                    "{w} reaches tool windows"
                );
            }
            assert!(v.get("remote").is_none());
        }
    }
}
