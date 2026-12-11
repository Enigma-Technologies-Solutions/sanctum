// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Library commands for a tool's saved data: export to a file, import from one, and the erase
//! step of "Delete tool and its data". The format and the checks are in `crate::tool_data`.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sqlx::Row;
use tauri::{command, Manager};

use crate::db::DbState;
use crate::tool_data::{
    build_file, check_target, parse_file, to_bytes, Job, Outcome, Target, ToolDataState,
    JOB_TIMEOUT_SECS, MAX_FILE_BYTES, SUPPORTED, UNSUPPORTED,
};

/// Whether keeping, exporting and importing tool data works here: false on Windows
/// (see [`SUPPORTED`]). The library hides those controls when it is false.
#[command]
pub fn tool_data_supported() -> bool {
    SUPPORTED
}

/// Run one job in a hidden window on the tool's origin, then close the window.
///
/// The tool's own window must be closed: its code must never share the origin with
/// Sanctum's page, and `open_tool_window` refuses while a job runs.
pub async fn run_job(app: &tauri::AppHandle, tool_id: &str, job: Job) -> Result<Outcome, String> {
    if !SUPPORTED {
        return Err(UNSUPPORTED.into());
    }
    let label = format!("tool-{tool_id}");
    if app.get_webview_window(&label).is_some() {
        return Err("Close the tool's window first, then try again.".into());
    }
    let state = app.state::<ToolDataState>();
    let (nonce, rx) = state.begin(tool_id, job)?;
    let result = async {
        crate::commands::runner::open_data_window(app, &label, &nonce)?;
        match tokio::time::timeout(Duration::from_secs(JOB_TIMEOUT_SECS), rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err("The tool's storage could not be reached.".to_string()),
            Err(_) => Err("The tool's storage did not answer in time.".to_string()),
        }
    }
    .await;
    if let Some(w) = app.get_webview_window(&label) {
        let _ = w.destroy();
    }
    state.end(tool_id);
    result
}

/// The tool as an import target: its app id, name and current checksum.
pub async fn load_target(pool: &sqlx::SqlitePool, tool_id: &str) -> Result<Target, String> {
    let row = sqlx::query("SELECT name, app_id, current_ver FROM tools WHERE id = $1")
        .bind(tool_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Tool not found: {tool_id}"))?;
    Ok(Target {
        app_id: row.try_get("app_id").unwrap_or(None),
        name: row.try_get("name").map_err(|e| e.to_string())?,
        checksum: row.try_get("current_ver").unwrap_or(None),
    })
}

/// Read at most [`MAX_FILE_BYTES`] of `path`, refusing anything larger.
pub fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    const TOO_LARGE: &str = "This file is too large to be Sanctum tool data.";
    let cannot = |e: std::io::Error| format!("Cannot read the file: {e}");
    let meta = std::fs::metadata(path).map_err(cannot)?;
    if !meta.is_file() {
        return Err("Choose a file, not a folder.".into());
    }
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(TOO_LARGE.into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(cannot)?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(cannot)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(TOO_LARGE.into());
    }
    Ok(bytes)
}

/// Write `bytes` to `path` through a temporary file beside it, readable only by the user on
/// macOS and Linux. The file can hold secrets.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp = dir.join(format!(
        ".sanctum-export-{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write = || -> std::io::Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Cannot save the file: {e}")
    })
}

/// A file name for the save dialog: the tool's name, kept to safe characters.
pub fn default_file_name(tool_name: &str) -> String {
    let base: String = tool_name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = base.trim_matches('-');
    let base: String = base.chars().take(60).collect();
    if base.is_empty() {
        "tool-data.json".into()
    } else {
        format!("{base}-data.json")
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    crate::commands::versioning::hash_bytes_hex(bytes)
}

async fn ask_save_path(app: &tauri::AppHandle, name: &str) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    if let Some(path) = crate::e2e::save_path(name) {
        return Some(path);
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Export tool data")
        .set_file_name(name)
        .add_filter("Sanctum tool data", &["json"])
        .save_file(move |p| {
            let _ = tx.send(p);
        });
    rx.await.ok().flatten().and_then(|p| p.into_path().ok())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    /// False when the person closed the save dialog.
    pub saved: bool,
    pub path: Option<String>,
    pub entries: u64,
    /// IndexedDB databases the tool has, which the file does not hold. `None`: unknown.
    pub indexed_db: Option<u32>,
}

/// Export a tool's `localStorage` to a file the person picks.
#[command]
pub async fn export_tool_data(
    app: tauri::AppHandle,
    db: tauri::State<'_, DbState>,
    tool_id: String,
) -> Result<ExportResult, String> {
    if !SUPPORTED {
        return Err(UNSUPPORTED.into());
    }
    let target = load_target(&db.0, &tool_id).await?;
    let checksum = target
        .checksum
        .clone()
        .ok_or("This tool has no version, so it has no data to export.")?;
    let out = run_job(&app, &tool_id, Job::Export).await?;
    let entries = out.entries.len() as u64;
    let file = build_file(
        &target.name,
        target.app_id.as_deref(),
        &checksum,
        out.entries,
        chrono::Utc::now(),
    );
    let bytes = to_bytes(&file)?;
    let Some(path) = ask_save_path(&app, &default_file_name(&target.name)).await else {
        return Ok(ExportResult {
            saved: false,
            path: None,
            entries,
            indexed_db: out.indexed_db,
        });
    };
    write_private(&path, &bytes)?;
    Ok(ExportResult {
        saved: true,
        path: Some(path.to_string_lossy().into_owned()),
        entries,
        indexed_db: out.indexed_db,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    /// The tool's name as the file gives it. Untrusted text, for display.
    pub name: String,
    pub app_id: Option<String>,
    pub exported_at: String,
    pub entries: usize,
    /// Both signed, same app id.
    pub same_app: bool,
    /// The file came from the version the tool runs now.
    pub same_version: bool,
    /// Hash of the file as read. The import must find the same bytes.
    pub file_sha256: String,
}

/// Check a file against a tool before importing it. Writes nothing.
pub fn preview(target: &Target, bytes: &[u8]) -> Result<ImportPreview, String> {
    let file = parse_file(bytes)?;
    let m = check_target(&file, target)?;
    Ok(ImportPreview {
        name: file.name,
        app_id: file.app_id,
        exported_at: file.exported_at,
        entries: file.entries.len(),
        same_app: m.same_app,
        same_version: m.same_version,
        file_sha256: sha256_hex(bytes),
    })
}

/// The entries to write, once the file has been checked again and is the one previewed.
pub fn entries_to_import(
    target: &Target,
    bytes: &[u8],
    file_sha256: &str,
) -> Result<Vec<crate::tool_data::Entry>, String> {
    if sha256_hex(bytes) != file_sha256 {
        return Err("The file changed after you chose it. Choose it again.".into());
    }
    let file = parse_file(bytes)?;
    check_target(&file, target)?;
    Ok(file.entries)
}

#[command]
pub async fn preview_tool_data_import(
    db: tauri::State<'_, DbState>,
    tool_id: String,
    path: String,
) -> Result<ImportPreview, String> {
    if !SUPPORTED {
        return Err(UNSUPPORTED.into());
    }
    let target = load_target(&db.0, &tool_id).await?;
    preview(&target, &read_limited(Path::new(&path))?)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub entries: u64,
}

/// Replace a tool's `localStorage` with the file's entries. Only the tool's storage changes:
/// approvals, versions and everything else in the library stay as they are.
#[command]
pub async fn import_tool_data(
    app: tauri::AppHandle,
    db: tauri::State<'_, DbState>,
    tool_id: String,
    path: String,
    file_sha256: String,
) -> Result<ImportResult, String> {
    if !SUPPORTED {
        return Err(UNSUPPORTED.into());
    }
    let target = load_target(&db.0, &tool_id).await?;
    let entries = entries_to_import(&target, &read_limited(Path::new(&path))?, &file_sha256)?;
    let out = run_job(&app, &tool_id, Job::Import(entries)).await?;
    Ok(ImportResult { entries: out.count })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn file(app_id: Option<&str>) -> Vec<u8> {
        to_bytes(&build_file(
            "Notes",
            app_id,
            SUM,
            vec![crate::tool_data::Entry {
                key: "k".into(),
                value: "v".into(),
            }],
            chrono::Utc::now(),
        ))
        .unwrap()
    }

    fn target(app_id: Option<&str>) -> Target {
        Target {
            app_id: app_id.map(str::to_string),
            name: "Notes".into(),
            checksum: Some(SUM.into()),
        }
    }

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sanctum-td-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn preview_then_import_needs_the_same_bytes() {
        let bytes = file(Some("sh.enigma.notes"));
        let p = preview(&target(Some("sh.enigma.notes")), &bytes).unwrap();
        assert!(p.same_app && p.same_version);
        assert_eq!(p.entries, 1);
        let got =
            entries_to_import(&target(Some("sh.enigma.notes")), &bytes, &p.file_sha256).unwrap();
        assert_eq!(got.len(), 1);
        // Swapped after the preview.
        let other = file(Some("sh.enigma.notes"));
        let mut changed = other.clone();
        changed.extend_from_slice(b"\n");
        assert!(
            entries_to_import(&target(Some("sh.enigma.notes")), &changed, &p.file_sha256)
                .unwrap_err()
                .contains("changed")
        );
    }

    #[test]
    fn preview_refuses_another_app() {
        let bytes = file(Some("sh.enigma.notes"));
        assert!(preview(&target(Some("sh.enigma.otp-vault")), &bytes).is_err());
        let sha = sha256_hex(&bytes);
        assert!(entries_to_import(&target(Some("sh.enigma.otp-vault")), &bytes, &sha).is_err());
    }

    #[test]
    fn large_files_are_refused_without_reading_them() {
        let d = tmp("big");
        let p = d.join("big.json");
        let f = std::fs::File::create(&p).unwrap();
        f.set_len(MAX_FILE_BYTES as u64 + 1).unwrap();
        assert!(read_limited(&p).unwrap_err().contains("too large"));
        assert!(read_limited(&d).is_err(), "a folder is not a file");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn exports_are_written_whole_and_private() {
        let d = tmp("write");
        let p = d.join("out.json");
        write_private(&p, b"one").unwrap();
        write_private(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // No temporary files left behind.
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn file_names_are_tame() {
        assert_eq!(default_file_name("OTP Vault"), "OTP-Vault-data.json");
        assert_eq!(default_file_name("../../x"), "x-data.json");
        assert_eq!(default_file_name("///"), "tool-data.json");
    }
}
