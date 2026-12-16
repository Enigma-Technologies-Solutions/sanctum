// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use sanctum_scan::{extract_description, extract_icon, extract_name};
use sqlx::Row;
use uuid::Uuid;

use crate::models::{ToolRecord, VersionRecord};
use crate::versioning::create_version_inner;

pub struct IngestResult {
    pub tool: ToolRecord,
    pub version: VersionRecord,
    pub is_new_tool: bool,
}

impl serde::Serialize for IngestResult {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("IngestResult", 3)?;
        st.serialize_field("tool", &self.tool)?;
        st.serialize_field("version", &self.version)?;
        st.serialize_field("isNewTool", &self.is_new_tool)?;
        st.end()
    }
}

/// Core ingest logic — create or update a tool from raw HTML.
pub async fn ingest_html_inner(
    pool: &sqlx::SqlitePool,
    data_dir: &std::path::Path,
    html: &str,
    source_filename: Option<&str>,
) -> Result<IngestResult, String> {
    ingest_html_with_id(pool, data_dir, html, source_filename, None).await
}

/// As [`ingest_html_inner`], but a new tool takes `reuse_id` instead of a fresh UUID. Only for
/// a signed app coming back after it was deleted with its data kept (see `kept_tool_data`).
pub async fn ingest_html_with_id(
    pool: &sqlx::SqlitePool,
    data_dir: &std::path::Path,
    html: &str,
    source_filename: Option<&str>,
    reuse_id: Option<&str>,
) -> Result<IngestResult, String> {
    if html.trim().is_empty() {
        return Err("HTML content is empty".into());
    }

    // Check it looks like HTML — permissive: any text with < is accepted
    // (AI tools don't always emit a full doctype)
    if !html.contains('<') {
        return Err("Content does not appear to be HTML".into());
    }

    let name = extract_name(html);
    let description = extract_description(html);
    let icon_data = extract_icon(html);

    // Check if a tool with this exact first-version SHA already exists
    let sha = crate::versioning::hash_bytes_hex(html.as_bytes());
    let existing_version = sqlx::query("SELECT tool_id FROM tool_versions WHERE id = $1")
        .bind(&sha)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;

    let (tool_id, is_new_tool) = if let Some(row) = existing_version {
        let tid: String = row.try_get("tool_id").map_err(|e| e.to_string())?;
        (tid, false)
    } else {
        // Is there already a tool with this name? If so, add a version.
        // (Heuristic: same name = same tool being updated by the user.)
        // In v0 we always create a new tool unless the sha matches exactly.
        let new_id = reuse_id
            .map(str::to_string)
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let now = chrono::Utc::now().timestamp_millis();

        // A real <title> wins. The file name is only a fallback, because "index.html"
        // would otherwise name every tool "index".
        let display_name = if name != "Unnamed Tool" {
            name.clone()
        } else {
            source_filename
                .filter(|f| !f.is_empty() && f != &"clipboard")
                .and_then(|f| std::path::Path::new(f).file_stem().and_then(|s| s.to_str()))
                .map(str::to_string)
                .unwrap_or_else(|| name.clone())
        };

        sqlx::query(
            "INSERT INTO tools (id, name, description, tags, icon_data, current_ver, created_at, updated_at)
             VALUES ($1, $2, $3, '[]', $4, NULL, $5, $5)",
        )
        .bind(&new_id)
        .bind(&display_name)
        .bind(&description)
        .bind(&icon_data)
        .bind(now)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

        (new_id, true)
    };

    let version = create_version_inner(pool, data_dir, &tool_id, html).await?;

    // Reload tool record
    let tool = load_tool_record(pool, &tool_id).await?;

    Ok(IngestResult {
        tool,
        version,
        is_new_tool,
    })
}

pub async fn load_tool_record(
    pool: &sqlx::SqlitePool,
    tool_id: &str,
) -> Result<ToolRecord, String> {
    let row = sqlx::query("SELECT * FROM tools WHERE id = $1")
        .bind(tool_id)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;

    let tags_json: String = row.try_get("tags").unwrap_or_else(|_| "[]".into());
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();

    let approvals_json: String = row.try_get("approvals").unwrap_or_else(|_| "[]".into());
    let approvals: Vec<crate::models::DetectedCapability> =
        serde_json::from_str(&approvals_json).unwrap_or_default();

    Ok(ToolRecord {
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
    })
}
