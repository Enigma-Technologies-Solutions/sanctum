// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use serde::{Deserialize, Serialize};

// ── Capability manifest ───────────────────────────────────────────────────────

// The capability types live in the `sanctum-scan` crate, shared with the `sanctum` CLI.
pub use sanctum_scan::{
    known_applet_name, CapabilityFeature, DetectedCapability, NetCapability, SmartcardCapability,
};

/// Per-version derived manifest — stored as JSON next to the version file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolManifest {
    pub name: String,
    pub version: String,
    pub checksum: String,
    pub detected: Vec<DetectedCapability>,
    /// Ed25519 signature over the manifest JSON (base64url). Always null in v0.
    pub signature: Option<String>,
}

impl ToolManifest {
    /// Returns a list of plain-language capability strings for display.
    pub fn plain_language_summary(&self) -> Vec<String> {
        if self.detected.is_empty() {
            return vec!["nothing beyond rendering HTML".into()];
        }
        self.detected
            .iter()
            .map(|c| c.to_plain_language())
            .collect()
    }
}

// ── Tool records (as returned by commands) ────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolRecord {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub icon_data: Option<String>,
    pub current_ver: Option<String>,
    /// User-approved capabilities for this tool. Subset of the current version's
    /// `detected` list. Drives dynamic CSP at run time — only approved capabilities
    /// are granted; everything else remains denied.
    pub approvals: Vec<DetectedCapability>,
    pub created_at: i64,
    pub updated_at: i64,
    /// `agent` for a tool written by an AI agent in Sanctum; `None` otherwise. Shown as a badge.
    /// It says where the file came from, not that it is safe, and it grants nothing.
    #[serde(default)]
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRecord {
    pub id: String,
    pub tool_id: String,
    pub version_num: i32,
    pub file_size: i64,
    pub checksum: String,
    pub manifest: ToolManifest,
    pub quarantined: bool,
    pub created_at: i64,
}

/// Where a version came from when it was installed from a signed `.sanctum` bundle.
/// A signature names a publisher; it grants no capability.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceRecord {
    pub version_id: String,
    pub app_id: String,
    pub publisher_key: String,
    pub publisher_name: Option<String>,
    /// `verified` (signer anchored) or `unknown_signer`.
    pub trust: String,
    pub name: String,
    pub version: String,
    pub issued_at: i64,
    pub installed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolWithVersion {
    pub tool: ToolRecord,
    pub current_version: Option<VersionRecord>,
    pub all_versions: Vec<VersionRecord>,
    /// Provenance of the current version, when it came from a signed bundle.
    #[serde(default)]
    pub provenance: Option<ProvenanceRecord>,
}
