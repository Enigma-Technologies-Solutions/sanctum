// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Install a tool from a signed `.sanctum` bundle.
//!
//! A bundle changes where a tool comes from and what we can say about who published it.
//! It does not change what the tool may do: the HTML goes through the same scan, is stored
//! under the same hash, runs under the same CSP, and starts with no approvals. The one extra
//! gate is that the scan must find nothing the publisher did not declare.

use std::path::Path;

use sanctum_bundle::{
    compare_versions, parse_bundle, parse_version, verify, Anchor, Trust, VerifyError,
};
use sanctum_scan::scan_html;
use serde::Serialize;
use sqlx::Row;

use crate::ingest::{ingest_html_with_id, load_tool_record};
pub use crate::models::ProvenanceRecord;
use crate::models::{DetectedCapability, ToolRecord, VersionRecord};
use crate::versioning::create_version_inner;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundleInstall {
    pub tool: ToolRecord,
    pub version: VersionRecord,
    pub is_new_tool: bool,
    pub provenance: ProvenanceRecord,
    /// Things worth telling the user that did not stop the install.
    pub warnings: Vec<String>,
}

/// An installed app and an update that names it are signed by different keys.
///
/// The interface shows both sides and lets the user choose to replace the tool anyway; the
/// registry never does. The tool keeps its id, and so its storage, so a replacement starts
/// again with no approvals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublisherChange {
    pub app_id: String,
    pub tool_name: String,
    pub installed_key: String,
    pub installed_publisher: Option<String>,
    pub new_key: String,
    pub new_publisher: Option<String>,
}

/// Why a bundle was not installed. `code` is stable for the interface: `publisher_changed`
/// (with `publisher_change` filled in) or `refused`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallError {
    pub code: &'static str,
    pub message: String,
    /// Boxed so `Result<_, InstallError>` stays small (clippy::result_large_err).
    pub publisher_change: Option<Box<PublisherChange>>,
}

impl std::fmt::Display for InstallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for InstallError {
    fn from(message: String) -> Self {
        InstallError {
            code: "refused",
            message,
            publisher_change: None,
        }
    }
}

impl From<&str> for InstallError {
    fn from(message: &str) -> Self {
        message.to_string().into()
    }
}

fn publisher_label(name: Option<&str>) -> String {
    name.map_or_else(|| "an unknown publisher".to_string(), str::to_string)
}

/// The key and publisher that signed the most recent install of `app_id`, if any.
pub async fn installed_publisher(
    pool: &sqlx::SqlitePool,
    app_id: &str,
) -> Result<Option<(String, Option<String>)>, String> {
    let row = sqlx::query(
        "SELECT publisher_key, publisher_name FROM bundle_provenance
         WHERE app_id = $1 ORDER BY installed_at DESC, rowid DESC LIMIT 1",
    )
    .bind(app_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    row.map(|r| {
        Ok((
            r.try_get::<String, _>("publisher_key")
                .map_err(|e| e.to_string())?,
            r.try_get::<Option<String>, _>("publisher_name")
                .map_err(|e| e.to_string())?,
        ))
    })
    .transpose()
}

/// Capabilities the scan found that the publisher did not declare (see `sanctum-scan`).
pub use sanctum_scan::undeclared;

fn parse_declared(raw: &[serde_json::Value]) -> Result<Vec<DetectedCapability>, String> {
    raw.iter()
        .map(|v| {
            serde_json::from_value::<DetectedCapability>(v.clone())
                .map_err(|e| format!("Bundle declares an unrecognised capability ({v}): {e}"))
        })
        .collect()
}

fn verify_message(e: VerifyError) -> String {
    match e {
        VerifyError::BadSignature | VerifyError::ChecksumMismatch { .. } => format!(
            "Refusing to install: {e}. The file was altered after it was signed, or it is not a genuine bundle."
        ),
        other => format!("Refusing to install: {other}."),
    }
}

async fn provenance_versions(
    pool: &sqlx::SqlitePool,
    app_id: &str,
) -> Result<Vec<(String, String)>, String> {
    let rows = sqlx::query("SELECT version_id, version FROM bundle_provenance WHERE app_id = $1")
        .bind(app_id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    rows.iter()
        .map(|r| {
            Ok((
                r.try_get::<String, _>("version_id")
                    .map_err(|e| e.to_string())?,
                r.try_get::<String, _>("version")
                    .map_err(|e| e.to_string())?,
            ))
        })
        .collect()
}

/// The tool id kept for `app_id` when it was deleted with its data kept, if `signer_key` is
/// the key that signed it then. Taking it removes the record: the id is about to be in use.
async fn take_kept_tool(
    pool: &sqlx::SqlitePool,
    app_id: &str,
    signer_key: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<String>, String> {
    let row = sqlx::query("SELECT tool_id, publisher_key FROM kept_tool_data WHERE app_id = $1")
        .bind(app_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
    let Some(row) = row else { return Ok(None) };
    let tool_id: String = row.try_get("tool_id").map_err(|e| e.to_string())?;
    let key: String = row.try_get("publisher_key").map_err(|e| e.to_string())?;
    if key != signer_key {
        warnings.push(
            "This app was deleted earlier with its data kept, but this copy is signed by a different key. It starts with no data."
                .into(),
        );
        return Ok(None);
    }
    // A row with this id should not exist. If one does, the id is not free to reuse.
    let taken = sqlx::query("SELECT 1 FROM tools WHERE id = $1")
        .bind(&tool_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .is_some();
    sqlx::query("DELETE FROM kept_tool_data WHERE app_id = $1")
        .bind(app_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    if taken {
        return Ok(None);
    }
    warnings.push("The data this app saved before it was deleted is back.".into());
    Ok(Some(tool_id))
}

/// Verify a bundle and install it. `anchors` and `now` are parameters so tests can supply
/// their own; the command passes the compiled-in anchors and the wall clock.
///
/// An update must be signed by the key that signed the installed app. A different key is
/// refused with `publisher_changed` unless `replace_publisher` is set, which only the user
/// can do, after seeing both publishers. A replaced tool loses its approvals.
pub async fn install_bundle_inner(
    pool: &sqlx::SqlitePool,
    data_dir: &Path,
    bundle_json: &str,
    anchors: &[Anchor],
    now: i64,
    replace_publisher: bool,
) -> Result<BundleInstall, InstallError> {
    // 1. Signature, hash, and who signed. Nothing is written before this passes.
    let bundle = parse_bundle(bundle_json).map_err(verify_message)?;
    let v = verify(&bundle, anchors, now).map_err(verify_message)?;
    let st = &v.statement;
    let html = bundle.html.as_str();

    // 2. The local scan must agree with the declaration. The scan runs on the bytes, exactly
    //    as for a loose file; nothing about the signature changes what it finds.
    let declared = parse_declared(&st.declared)?;
    let missing = undeclared(&scan_html(html), &declared);
    if !missing.is_empty() {
        return Err(format!(
            "Refusing to install: the file uses capabilities the publisher did not declare: {}.",
            missing.join("; ")
        )
        .into());
    }

    // 3. App identity and downgrade protection.
    let new_ver = parse_version(&st.version).ok_or("Bundle version is invalid")?;
    let sha_hex = st.checksum.trim_start_matches("sha256:").to_string();
    let mut warnings = Vec::new();

    let by_app = sqlx::query("SELECT id FROM tools WHERE app_id = $1")
        .bind(&st.app_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;

    let mut known_tool: Option<String> = match by_app {
        Some(r) => Some(r.try_get("id").map_err(|e| e.to_string())?),
        None => None,
    };

    // The publisher pin: an installed app's updates come from the key that signed it.
    // Checked before anything else about the update, and before anything is written.
    let mut publisher_replaced = false;
    if let Some(tool_id) = &known_tool {
        if let Some((installed_key, installed_name)) = installed_publisher(pool, &st.app_id).await?
        {
            if installed_key != v.signer_key {
                let new_name = match &v.trust {
                    Trust::Anchored { publisher } => Some(publisher.clone()),
                    Trust::Unanchored { .. } => None,
                };
                if !replace_publisher {
                    let tool_name: String =
                        sqlx::query_scalar("SELECT name FROM tools WHERE id = $1")
                            .bind(tool_id)
                            .fetch_one(pool)
                            .await
                            .map_err(|e| e.to_string())?;
                    return Err(InstallError {
                        code: "publisher_changed",
                        message: format!(
                            "Refusing to update {tool_name}: it was installed from {} (key {installed_key}), but this file is signed by {} (key {}). An update must come from the same publisher, so nothing was changed.",
                            publisher_label(installed_name.as_deref()),
                            publisher_label(new_name.as_deref()),
                            v.signer_key,
                        ),
                        publisher_change: Some(Box::new(PublisherChange {
                            app_id: st.app_id.clone(),
                            tool_name,
                            installed_key,
                            installed_publisher: installed_name,
                            new_key: v.signer_key.clone(),
                            new_publisher: new_name,
                        })),
                    });
                }
                publisher_replaced = true;
                warnings.push(format!(
                    "You replaced the publisher: this tool now comes from {} instead of {}. Its approvals were removed; its stored data was kept.",
                    publisher_label(new_name.as_deref()),
                    publisher_label(installed_name.as_deref()),
                ));
            }
        }
    }

    if known_tool.is_some() {
        for (version_id, installed) in provenance_versions(pool, &st.app_id).await? {
            let Some(old) = parse_version(&installed) else {
                continue;
            };
            match compare_versions(&new_ver, &old) {
                std::cmp::Ordering::Less => {
                    return Err(format!(
                        "Refusing to install {} {}: version {} is already installed. Bundles cannot move an app backwards; use Roll back on the tool if you mean to.",
                        st.name, st.version, installed
                    ).into());
                }
                std::cmp::Ordering::Equal if version_id != sha_hex => {
                    return Err(format!(
                        "Refusing to install: version {} of {} is already installed with different contents.",
                        installed, st.name
                    ).into());
                }
                _ => {}
            }
        }
    } else {
        // Same bytes may already be in the library as a loose file. Adopt that tool rather
        // than fail on the content-addressed primary key, unless it belongs to another app.
        if let Some(r) = sqlx::query(
            "SELECT t.id AS id, t.app_id AS app_id
             FROM tool_versions v JOIN tools t ON t.id = v.tool_id WHERE v.id = $1",
        )
        .bind(&sha_hex)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        {
            let other: Option<String> = r.try_get("app_id").unwrap_or(None);
            if let Some(other) = other {
                return Err(format!(
                    "Refusing to install: these exact bytes are already installed as a different app ({other})."
                ).into());
            }
            known_tool = Some(r.try_get("id").map_err(|e| e.to_string())?);
            warnings.push(
                "This file was already in your library; it now carries the publisher's signature."
                    .into(),
            );
        }
    }

    // The provenance record for these exact bytes keeps the key that signed them. Only a
    // publisher replacement the user chose may record another key over it. The app-level pin
    // above already covers this; it is checked again here so it holds before anything is
    // written, whatever the history of the app's other versions.
    let recorded_key: Option<String> =
        sqlx::query_scalar("SELECT publisher_key FROM bundle_provenance WHERE version_id = $1")
            .bind(&sha_hex)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    if let Some(recorded_key) = recorded_key {
        if recorded_key != v.signer_key && !publisher_replaced {
            return Err(format!(
                "Refusing to install: this exact file is already recorded as signed by key {recorded_key}, and this copy is signed by key {}. Nothing was changed.",
                v.signer_key
            )
            .into());
        }
    }

    // 4. Store. Same code path as a loose file, so the hash, manifest and scan are identical.
    let (tool_id, version, is_new_tool) = match known_tool {
        Some(tid) => {
            let ver = create_version_inner(pool, data_dir, &tid, html).await?;
            (tid, ver, false)
        }
        None => {
            // An app deleted with its data kept comes back under its old id, so its origin
            // and the data the WebView holds for it are the same as before. Only for the same
            // publisher key: an app id alone is a name anyone can put in a statement.
            let kept = take_kept_tool(pool, &st.app_id, &v.signer_key, &mut warnings).await?;
            // Display name comes from the file itself, as for a loose file: a publisher
            // that nobody vouches for does not get to choose what the library calls it.
            let r = ingest_html_with_id(pool, data_dir, html, None, kept.as_deref()).await?;
            (r.tool.id, r.version, true)
        }
    };
    if version.id != sha_hex {
        return Err("Internal error: stored hash differs from the signed checksum".into());
    }

    sqlx::query("UPDATE tools SET app_id = $1 WHERE id = $2")
        .bind(&st.app_id)
        .bind(&tool_id)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;

    // Approvals were given to the old publisher's tool, not to this one.
    if publisher_replaced {
        sqlx::query("UPDATE tools SET approvals = '[]' WHERE id = $1")
            .bind(&tool_id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }

    // 5. Record provenance next to the version.
    let (trust, publisher_name) = match &v.trust {
        Trust::Anchored { publisher } => ("verified", Some(publisher.clone())),
        Trust::Unanchored { reason } => {
            if let Some(r) = reason {
                warnings.push(format!("Publisher could not be confirmed: {r}."));
            }
            ("unknown_signer", None)
        }
    };
    let installed_at = chrono::Utc::now().timestamp_millis();
    let statement_json = serde_json::to_string(st).map_err(|e| e.to_string())?;
    let signature_json = serde_json::to_string(&bundle.signature).map_err(|e| e.to_string())?;
    // An existing record is rewritten only by the same key, or after the user chose to
    // replace the publisher ($12). Anything else changes no row and is refused below.
    let recorded = sqlx::query(
        "INSERT INTO bundle_provenance
         (version_id, app_id, publisher_key, publisher_name, trust, name, version,
          statement, signature, issued_at, installed_at)
         VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
         ON CONFLICT(version_id) DO UPDATE SET
           publisher_key = excluded.publisher_key, publisher_name = excluded.publisher_name,
           trust = excluded.trust, statement = excluded.statement,
           signature = excluded.signature, installed_at = excluded.installed_at
         WHERE bundle_provenance.publisher_key = excluded.publisher_key OR $12",
    )
    .bind(&version.id)
    .bind(&st.app_id)
    .bind(&v.signer_key)
    .bind(&publisher_name)
    .bind(trust)
    .bind(&st.name)
    .bind(&st.version)
    .bind(&statement_json)
    .bind(&signature_json)
    .bind(st.issued_at)
    .bind(installed_at)
    .bind(publisher_replaced)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    if recorded.rows_affected() != 1 {
        return Err(
            "Internal error: the provenance record for this version belongs to another key and was not changed."
                .into(),
        );
    }

    Ok(BundleInstall {
        tool: load_tool_record(pool, &tool_id).await?,
        provenance: ProvenanceRecord {
            version_id: version.id.clone(),
            app_id: st.app_id.clone(),
            publisher_key: v.signer_key,
            publisher_name,
            trust: trust.into(),
            name: st.name.clone(),
            version: st.version.clone(),
            issued_at: st.issued_at,
            installed_at,
        },
        version,
        is_new_tool,
        warnings,
    })
}

/// Provenance for a specific version, if it came from a signed bundle.
pub async fn load_provenance(
    pool: &sqlx::SqlitePool,
    version_id: &str,
) -> Option<ProvenanceRecord> {
    let r = sqlx::query("SELECT * FROM bundle_provenance WHERE version_id = $1")
        .bind(version_id)
        .fetch_optional(pool)
        .await
        .ok()??;
    Some(ProvenanceRecord {
        version_id: r.try_get("version_id").unwrap_or_default(),
        app_id: r.try_get("app_id").unwrap_or_default(),
        publisher_key: r.try_get("publisher_key").unwrap_or_default(),
        publisher_name: r.try_get("publisher_name").unwrap_or(None),
        trust: r.try_get("trust").unwrap_or_default(),
        name: r.try_get("name").unwrap_or_default(),
        version: r.try_get("version").unwrap_or_default(),
        issued_at: r.try_get("issued_at").unwrap_or(0),
        installed_at: r.try_get("installed_at").unwrap_or(0),
    })
}
