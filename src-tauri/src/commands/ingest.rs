// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use tauri::command;

use crate::db::DbState;
use crate::AppDataDir;

pub use sanctum_library::ingest::{
    ingest_html_inner, ingest_html_with_id, load_tool_record, IngestResult,
};

// ── Tauri commands ────────────────────────────────────────────────────────────

/// Ingest an HTML file from a filesystem path.
/// Used by drag-and-drop and the "Open file" dialog path (path returned by
/// the dialog plugin, file read on the Rust side — no fs plugin needed in JS).
#[command]
pub async fn ingest_from_path(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
    path: String,
) -> Result<IngestResult, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    let html = std::fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read file '{}': {}", path, e))?;
    let filename = std::path::Path::new(&path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string());
    ingest_html_inner(&db.0, &data_dir.0, &html, filename.as_deref()).await
}

#[command]
pub async fn ingest_html(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
    html: String,
    source_filename: Option<String>,
) -> Result<IngestResult, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    ingest_html_inner(&db.0, &data_dir.0, &html, source_filename.as_deref()).await
}

/// Read text from the OS clipboard and ingest it as an HTML tool.
/// Errors with a clear message if clipboard is empty or doesn't look like HTML.
#[command]
pub async fn ingest_from_clipboard(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
) -> Result<IngestResult, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    let html = read_clipboard()?;
    ingest_html_inner(&db.0, &data_dir.0, &html, Some("clipboard")).await
}

fn read_clipboard() -> Result<String, String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?;
    cb.get_text()
        .map_err(|e| format!("Clipboard read error: {e}"))
}

/// Add a new version to an existing tool from the OS clipboard.
/// Errors if the tool_id does not exist.
#[command]
pub async fn update_tool_from_clipboard(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
    tool_id: String,
) -> Result<crate::models::VersionRecord, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    let html = read_clipboard()?;
    verify_tool_exists(&db.0, &tool_id).await?;
    crate::commands::versioning::create_version_inner(&db.0, &data_dir.0, &tool_id, &html).await
}

/// Add a new version to an existing tool from a file path.
#[command]
pub async fn update_tool_from_path(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
    tool_id: String,
    path: String,
) -> Result<crate::models::VersionRecord, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    let html = std::fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read file '{}': {}", path, e))?;
    verify_tool_exists(&db.0, &tool_id).await?;
    crate::commands::versioning::create_version_inner(&db.0, &data_dir.0, &tool_id, &html).await
}

async fn verify_tool_exists(pool: &sqlx::SqlitePool, tool_id: &str) -> Result<(), String> {
    sqlx::query("SELECT id FROM tools WHERE id = $1")
        .bind(tool_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("Tool not found: {tool_id}"))?;
    Ok(())
}
