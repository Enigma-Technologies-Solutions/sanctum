// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Sanctum's library on disk, without the app.
//!
//! The database and its migrations, storing a tool's versions, and installing a signed
//! bundle, with every check the app makes (signature, declaration, downgrade, the publisher
//! pin). The desktop app re-exports these modules and adds its Tauri commands on top; the
//! `sanctum` CLI calls them directly. One implementation, so `sanctum add` refuses exactly
//! what the app refuses.

pub mod bundle;
pub mod db;
pub mod ingest;
pub mod list;
pub mod models;
pub mod versioning;

use std::path::{Path, PathBuf};

/// The app's bundle identifier (`identifier` in tauri.conf.json). The library lives in a
/// folder of this name under the platform's data directory.
pub const IDENTIFIER: &str = "sh.enigma.sanctum";

/// The database file inside a library folder.
pub const DB_FILE: &str = "sanctum.db";

/// Where the app keeps its library for the current user: Tauri's `app_data_dir()`, which is
/// `dirs::data_dir()` joined with the identifier.
///
/// - macOS: `~/Library/Application Support/sh.enigma.sanctum`
/// - Linux: `$XDG_DATA_HOME/sh.enigma.sanctum`, else `~/.local/share/sh.enigma.sanctum`
/// - Windows: `%APPDATA%\sh.enigma.sanctum` (the roaming profile)
pub fn default_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join(IDENTIFIER))
}

/// Whether `dir` holds a library (its database file exists).
pub fn exists(dir: &Path) -> bool {
    dir.join(DB_FILE).is_file()
}

/// Open the library in `dir` for writing, creating it if needed, the way the app does at
/// launch: the folder, its `tools` folder, the database and its migrations.
pub async fn open_or_create(dir: &Path) -> Result<sqlx::SqlitePool, String> {
    std::fs::create_dir_all(dir.join("tools"))
        .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let pool = db::create_pool(dir)
        .await
        .map_err(|e| format!("cannot open {}: {e}", dir.join(DB_FILE).display()))?;
    db::run_migrations(&pool)
        .await
        .map_err(|e| format!("cannot prepare the library database: {e}"))?;
    Ok(pool)
}

/// Open an existing library read-only. Creates nothing and runs no migrations.
pub async fn open_read_only(dir: &Path) -> Result<sqlx::SqlitePool, String> {
    let path = dir.join(DB_FILE);
    if !path.is_file() {
        return Err(format!("no Sanctum library at {}", dir.display()));
    }
    db::open_read_only(&path)
        .await
        .map_err(|e| format!("cannot open {}: {e}", path.display()))
}
