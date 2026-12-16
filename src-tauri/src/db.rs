// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! The database lives in the `sanctum-library` crate, shared with the `sanctum` CLI.

use sqlx::SqlitePool;

pub use sanctum_library::db::{create_pool, run_migrations};

pub struct DbState(pub SqlitePool);
