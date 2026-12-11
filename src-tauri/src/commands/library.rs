// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use sqlx::Row;
use tauri::command;

use crate::commands::ingest::load_tool_record;
use crate::db::DbState;
use crate::models::{ToolManifest, ToolRecord, ToolWithVersion, VersionRecord};

fn parse_version_row(row: &sqlx::sqlite::SqliteRow) -> Result<VersionRecord, String> {
    let manifest_json: String = row.try_get("manifest").map_err(|e| e.to_string())?;
    let manifest: ToolManifest = serde_json::from_str(&manifest_json).map_err(|e| e.to_string())?;
    Ok(VersionRecord {
        id: row.try_get("id").map_err(|e| e.to_string())?,
        tool_id: row.try_get("tool_id").map_err(|e| e.to_string())?,
        version_num: row.try_get("version_num").unwrap_or(1),
        file_size: row.try_get("file_size").unwrap_or(0),
        checksum: row.try_get("checksum").map_err(|e| e.to_string())?,
        manifest,
        quarantined: row.try_get::<i32, _>("quarantined").unwrap_or(0) != 0,
        created_at: row.try_get("created_at").unwrap_or(0),
    })
}

#[command]
pub async fn list_tools(db: tauri::State<'_, DbState>) -> Result<Vec<ToolWithVersion>, String> {
    let tools = sqlx::query("SELECT * FROM tools ORDER BY updated_at DESC")
        .fetch_all(&db.0)
        .await
        .map_err(|e| e.to_string())?;

    let mut result = Vec::new();
    for row in tools {
        let tags_json: String = row.try_get("tags").unwrap_or_else(|_| "[]".into());
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let approvals_json: String = row.try_get("approvals").unwrap_or_else(|_| "[]".into());
        let approvals: Vec<crate::models::DetectedCapability> =
            serde_json::from_str(&approvals_json).unwrap_or_default();
        let tool = ToolRecord {
            id: row.try_get("id").map_err(|e| e.to_string())?,
            name: row.try_get("name").map_err(|e| e.to_string())?,
            description: row.try_get("description").unwrap_or_default(),
            tags,
            icon_data: row.try_get("icon_data").unwrap_or(None),
            current_ver: row.try_get("current_ver").unwrap_or(None),
            approvals,
            created_at: row.try_get("created_at").unwrap_or(0),
            updated_at: row.try_get("updated_at").unwrap_or(0),
            origin: row.try_get("origin").unwrap_or(None),
        };

        let versions =
            sqlx::query("SELECT * FROM tool_versions WHERE tool_id = $1 ORDER BY version_num DESC")
                .bind(&tool.id)
                .fetch_all(&db.0)
                .await
                .map_err(|e| e.to_string())?;

        let version_records: Vec<VersionRecord> = versions
            .iter()
            .filter_map(|r| parse_version_row(r).ok())
            .collect();

        let current_version = tool
            .current_ver
            .as_ref()
            .and_then(|cv| version_records.iter().find(|v| &v.id == cv).cloned());

        let provenance = match &current_version {
            Some(v) => crate::commands::bundle::load_provenance(&db.0, &v.id).await,
            None => None,
        };

        result.push(ToolWithVersion {
            tool,
            current_version,
            all_versions: version_records,
            provenance,
        });
    }
    Ok(result)
}

#[command]
pub async fn get_tool(
    db: tauri::State<'_, DbState>,
    tool_id: String,
) -> Result<ToolWithVersion, String> {
    let tool = load_tool_record(&db.0, &tool_id).await?;

    let versions =
        sqlx::query("SELECT * FROM tool_versions WHERE tool_id = $1 ORDER BY version_num DESC")
            .bind(&tool_id)
            .fetch_all(&db.0)
            .await
            .map_err(|e| e.to_string())?;

    let version_records: Vec<VersionRecord> = versions
        .iter()
        .filter_map(|r| parse_version_row(r).ok())
        .collect();

    let current_version = tool
        .current_ver
        .as_ref()
        .and_then(|cv| version_records.iter().find(|v| &v.id == cv).cloned());

    let provenance = match &current_version {
        Some(v) => crate::commands::bundle::load_provenance(&db.0, &v.id).await,
        None => None,
    };

    Ok(ToolWithVersion {
        tool,
        current_version,
        all_versions: version_records,
        provenance,
    })
}

#[derive(serde::Deserialize)]
pub struct MetadataUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
}

#[command]
pub async fn update_metadata(
    db: tauri::State<'_, DbState>,
    tool_id: String,
    update: MetadataUpdate,
) -> Result<ToolRecord, String> {
    let now = chrono::Utc::now().timestamp_millis();

    if let Some(ref name) = update.name {
        sqlx::query("UPDATE tools SET name = $1, updated_at = $2 WHERE id = $3")
            .bind(name)
            .bind(now)
            .bind(&tool_id)
            .execute(&db.0)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(ref description) = update.description {
        sqlx::query("UPDATE tools SET description = $1, updated_at = $2 WHERE id = $3")
            .bind(description)
            .bind(now)
            .bind(&tool_id)
            .execute(&db.0)
            .await
            .map_err(|e| e.to_string())?;
    }
    if let Some(ref tags) = update.tags {
        let tags_json = serde_json::to_string(tags).map_err(|e| e.to_string())?;
        sqlx::query("UPDATE tools SET tags = $1, updated_at = $2 WHERE id = $3")
            .bind(&tags_json)
            .bind(now)
            .bind(&tool_id)
            .execute(&db.0)
            .await
            .map_err(|e| e.to_string())?;
    }

    load_tool_record(&db.0, &tool_id).await
}

/// Remove a tool from the library: its files, its rows, and every version.
///
/// The WebView keeps the tool's saved data under its origin, which is its id, and this does
/// not touch that. With `keep_data`, a signed app's id is recorded with its publisher key, so
/// adding the same app again from the same key gets the same id and finds its data. A tool
/// added from a file has nothing to match it by, so its data stays on disk but no new copy can
/// reach it. Without `keep_data` the caller has already erased the data (tool_data::Job::Clear),
/// and any record of the id is dropped.
pub async fn delete_tool_inner(
    pool: &sqlx::SqlitePool,
    data_dir: &std::path::Path,
    tool_id: &str,
    keep_data: bool,
) -> Result<(), String> {
    // Read before the rows go: the cascade below removes the provenance.
    let kept: Option<(String, String)> = if keep_data {
        match sqlx::query(
            "SELECT t.app_id AS app_id, p.publisher_key AS publisher_key
             FROM tools t JOIN bundle_provenance p ON p.version_id = t.current_ver
             WHERE t.id = $1 AND t.app_id IS NOT NULL",
        )
        .bind(tool_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        {
            Some(r) => Some((
                r.try_get("app_id").map_err(|e| e.to_string())?,
                r.try_get("publisher_key").map_err(|e| e.to_string())?,
            )),
            None => None,
        }
    } else {
        None
    };

    // Remove content-addressed files. Best-effort — don't fail if already gone.
    let tool_dir = data_dir.join("tools").join(tool_id);
    if tool_dir.exists() {
        std::fs::remove_dir_all(&tool_dir).map_err(|e| e.to_string())?;
    }

    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    // DB delete — FK cascade removes tool_versions rows.
    sqlx::query("DELETE FROM tools WHERE id = $1")
        .bind(tool_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM kept_tool_data WHERE tool_id = $1")
        .bind(tool_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    if let Some((app_id, key)) = kept {
        sqlx::query(
            "INSERT OR REPLACE INTO kept_tool_data (app_id, tool_id, publisher_key, kept_at)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(&app_id)
        .bind(tool_id)
        .bind(&key)
        .bind(chrono::Utc::now().timestamp_millis())
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    }
    tx.commit().await.map_err(|e| e.to_string())
}

/// Delete a tool. With `delete_data`, what it saved is erased first, through a hidden window
/// on its origin; if that fails, nothing is deleted.
#[command]
pub async fn delete_tool(
    app: tauri::AppHandle,
    db: tauri::State<'_, DbState>,
    data_dir: tauri::State<'_, crate::AppDataDir>,
    paths: tauri::State<'_, crate::ActiveToolPaths>,
    tool_id: String,
    delete_data: Option<bool>,
) -> Result<(), String> {
    // On Windows nothing is kept or erased: Delete leaves the data behind, unreachable, as it
    // always has (crate::tool_data::SUPPORTED).
    let supported = crate::tool_data::SUPPORTED;
    let delete_data = supported && delete_data.unwrap_or(false);
    // Must exist: erasing opens a window on this id's origin.
    load_tool_record(&db.0, &tool_id).await?;
    if delete_data {
        crate::commands::tool_data::run_job(&app, &tool_id, crate::tool_data::Job::Clear)
            .await
            .map_err(|e| format!("The tool was not deleted. {e}"))?;
    }

    // Remove from active protocol handler state
    {
        let mut map = paths.0.lock().unwrap();
        map.remove(&tool_id);
    }

    delete_tool_inner(&db.0, &data_dir.0, &tool_id, supported && !delete_data).await
}
