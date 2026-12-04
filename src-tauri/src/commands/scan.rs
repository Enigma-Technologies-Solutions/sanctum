// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! The scan itself lives in the `sanctum-scan` crate so the `sanctum` CLI runs exactly
//! the same code. This module re-exports it and holds the Tauri commands.

use tauri::command;

use crate::models::{DetectedCapability, ToolManifest};

pub use sanctum_scan::{extract_description, extract_icon, extract_name, is_valid_host, scan_html};

// ── Tauri commands ────────────────────────────────────────────────────────────

#[command]
pub fn scan_capabilities(html: String) -> Vec<DetectedCapability> {
    scan_html(&html)
}

/// Map a derived manifest to a set of granted Tauri capability identifiers.
///
/// v0: always returns empty — deny-all regardless of what's detected.
/// The enforcement seam: in v1+, detected capabilities that the user has
/// approved map to real Tauri capability identifiers here. The tool window
/// is then opened with a dynamic capability set instead of the static
/// tool-default (empty) capability.
///
/// Example v1 mapping (not implemented):
///   Camera  → "camera:allow-open-media-stream"
///   Net     → inject <allowed-host> into a dynamic CSP header
#[command]
pub fn capabilities_for_manifest(_manifest: ToolManifest) -> Vec<String> {
    // v0-todo(v1): map manifest.detected → granted capability identifiers
    vec![]
}
