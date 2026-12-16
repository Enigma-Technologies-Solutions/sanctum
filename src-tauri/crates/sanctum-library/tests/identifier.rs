// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! The CLI finds the app's library by the app's identifier. If the app is ever renamed,
//! this fails rather than the CLI quietly writing to a folder the app never reads.

#[test]
fn the_identifier_is_the_apps() {
    let conf = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tauri.conf.json"),
    )
    .unwrap();
    let v: serde_json::Value = serde_json::from_str(&conf).unwrap();
    assert_eq!(v["identifier"], sanctum_library::IDENTIFIER);
}

#[tokio::test]
async fn a_library_made_here_opens_again_and_migrates_again() {
    let dir = std::env::temp_dir().join(format!("sanctum-library-{}", uuid::Uuid::new_v4()));
    let pool = sanctum_library::open_or_create(&dir).await.unwrap();
    pool.close().await;
    assert!(sanctum_library::exists(&dir));
    assert!(dir.join("tools").is_dir());
    let pool = sanctum_library::open_or_create(&dir).await.unwrap();
    pool.close().await;
    let ro = sanctum_library::open_read_only(&dir).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tools")
        .fetch_one(&ro)
        .await
        .unwrap();
    assert_eq!(n, 0);
    ro.close().await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(sanctum_library::open_read_only(&dir).await.is_err());
}
