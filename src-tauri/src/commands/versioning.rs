// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use sqlx::Row;
use tauri::command;

use crate::db::DbState;
use crate::models::VersionRecord;
use crate::AppDataDir;

pub use sanctum_library::versioning::{create_version_inner, hash_bytes, hash_bytes_hex};

#[command]
pub fn compute_checksum(html: String) -> String {
    hash_bytes(html.as_bytes())
}

/// Add a new version of an existing tool.
/// Also used internally by ingest_html for version creation.
#[command]
pub async fn create_version(
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, AppDataDir>,
    tool_id: String,
    html: String,
) -> Result<VersionRecord, String> {
    crate::policy::allow_add(crate::policy::Source::Html)?;
    create_version_inner(&db.0, &data_dir.0, &tool_id, &html).await
}

#[command]
pub async fn rollback_version(
    db: tauri::State<'_, DbState>,
    tool_id: String,
    version_id: String,
) -> Result<(), String> {
    let row =
        sqlx::query("SELECT id, quarantined FROM tool_versions WHERE id = $1 AND tool_id = $2")
            .bind(&version_id)
            .bind(&tool_id)
            .fetch_optional(&db.0)
            .await
            .map_err(|e| e.to_string())?;

    match row {
        None => return Err("Version not found for this tool".into()),
        Some(r) => {
            let quarantined: i32 = r.try_get("quarantined").unwrap_or(0);
            if quarantined != 0 {
                return Err("Cannot roll back to a quarantined version".into());
            }
        }
    }

    let now = chrono::Utc::now().timestamp_millis();
    sqlx::query("UPDATE tools SET current_ver = $1, updated_at = $2 WHERE id = $3")
        .bind(&version_id)
        .bind(now)
        .bind(&tool_id)
        .execute(&db.0)
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}
