// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Reading the library: every tool with its versions and, for a signed one, who signed it.

use sqlx::Row;

use crate::bundle::load_provenance;
use crate::models::{DetectedCapability, ToolManifest, ToolRecord, ToolWithVersion, VersionRecord};

pub fn parse_version_row(row: &sqlx::sqlite::SqliteRow) -> Result<VersionRecord, String> {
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

/// Every tool, most recently changed first.
pub async fn list_tools(pool: &sqlx::SqlitePool) -> Result<Vec<ToolWithVersion>, String> {
    let tools = sqlx::query("SELECT * FROM tools ORDER BY updated_at DESC")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut result = Vec::new();
    for row in tools {
        let tags_json: String = row.try_get("tags").unwrap_or_else(|_| "[]".into());
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
        let approvals_json: String = row.try_get("approvals").unwrap_or_else(|_| "[]".into());
        let approvals: Vec<DetectedCapability> =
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
                .fetch_all(pool)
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
            Some(v) => load_provenance(pool, &v.id).await,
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
