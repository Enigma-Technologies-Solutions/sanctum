// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Organisation policy. The rules, the file locations and the checks live in
//! `crates/sanctum-policy`, shared with the `sanctum` command line, so both enforce the same
//! policy with the same code. This module adds the Tauri command and the one helper the
//! commands that add a tool call.
//!
//! Where each check is called (docs/enterprise-trust.md, "Where each rule is enforced"):
//!
//! - `check_add`: every command that adds a tool or a version (`ingest_*`, `create_version`,
//!   `update_tool_from_*`, `ingest_bundle_from_path`, `install_*_from_registry`,
//!   `agent_add_draft`). A test below fails if one of them stops calling it.
//! - `check_run`: `open_tool_window` after the integrity check, and `agent_preview_draft`.
//! - `create_allowed`: `AgentState::enabled`, so every agent command refuses.

pub use sanctum_policy::{
    check_add, check_run, create_allowed, load, status, AddFacts, PolicyState, PolicyStatus, Source,
};

/// May a tool arriving from `source` be added? Reads the policy now, so a change applies
/// without a restart.
pub fn allow_add(source: Source) -> Result<(), String> {
    check_add(&load(), AddFacts { source })
}

#[tauri::command]
pub fn get_policy_status() -> PolicyStatus {
    status(&load())
}

#[cfg(test)]
mod tests {
    /// Every command that adds a tool, the file it is in, and the source it must check.
    const ADDERS: &[(&str, &str, &str)] = &[
        ("commands/ingest.rs", "ingest_from_path", "Html"),
        ("commands/ingest.rs", "ingest_html", "Html"),
        ("commands/ingest.rs", "ingest_from_clipboard", "Html"),
        ("commands/ingest.rs", "update_tool_from_clipboard", "Html"),
        ("commands/ingest.rs", "update_tool_from_path", "Html"),
        ("commands/versioning.rs", "create_version", "Html"),
        ("commands/bundle.rs", "ingest_bundle_from_path", "Bundle"),
        ("registry/commands.rs", "install_from_registry", "Registry"),
        (
            "registry/commands.rs",
            "install_all_from_registry",
            "Registry",
        ),
        ("agent/commands.rs", "agent_add_draft", "Html"),
    ];

    fn source_of(file: &str) -> String {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(file);
        std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
    }

    /// The body of `pub async fn name(` up to the next command.
    fn body<'a>(src: &'a str, name: &str) -> &'a str {
        let start = src
            .find(&format!("pub async fn {name}("))
            .unwrap_or_else(|| panic!("{name} not found"));
        let rest = &src[start..];
        let end = rest[1..].find("#[").map_or(rest.len(), |i| i + 1);
        &rest[..end]
    }

    #[test]
    fn every_command_that_adds_a_tool_checks_the_policy_first() {
        for (file, name, source) in ADDERS {
            let src = source_of(file);
            let b = body(&src, name);
            let want = format!("crate::policy::allow_add(crate::policy::Source::{source})");
            let at = b
                .find(&want)
                .unwrap_or_else(|| panic!("{name} must call {want}"));
            // Before anything is read, fetched or written.
            for later in ["_inner(", ".install", "read_clipboard()", "read_to_string"] {
                if let Some(i) = b.find(later) {
                    assert!(at < i, "{name}: the policy check must come before {later}");
                }
            }
        }
    }

    #[test]
    fn every_adding_command_in_the_handler_is_listed() {
        // A new command whose name says it adds a tool must be added to ADDERS.
        let lib = source_of("lib.rs");
        let listed: Vec<&str> = ADDERS.iter().map(|(_, n, _)| *n).collect();
        for word in [
            "ingest",
            "install_",
            "create_version",
            "update_tool_from",
            "add_draft",
        ] {
            for line in lib.lines() {
                let name = line.trim().trim_end_matches(',');
                let name = name.rsplit("::").next().unwrap_or(name);
                if name.contains(word) && !name.contains(' ') && name != "install_update" {
                    assert!(
                        listed.contains(&name),
                        "{name} adds a tool but is not in ADDERS"
                    );
                }
            }
        }
    }
}
