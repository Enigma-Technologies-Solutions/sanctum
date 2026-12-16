// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! `sanctum add` and `sanctum list` against real libraries in temporary folders.

use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use rand_core::OsRng;
use sanctum_bundle::{key_id, sign_bundle, StatementInput};
use sanctum_cli::{library_dir, run_at, Outcome, EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE};
use serde_json::{json, Value};

/// Inside the validity of the certificates on the published bundles.
const PINNED: i64 = 1_795_500_000;
const APP: &str = "com.example.notes";

fn sanctum(args: &[&str]) -> Outcome {
    run_at(
        &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        PINNED,
    )
}

fn json_of(o: &Outcome) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {o:?}"))
}

fn published(app: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/registry/v1/bundles");
    std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{app}-"))
        })
        .unwrap_or_else(|| panic!("no published bundle for {app}"))
        .to_string_lossy()
        .into_owned()
}

/// A folder for bundles and, inside it, a library path that does not exist yet.
struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!(
            "sanctum-cli-{tag}-{}-{}",
            std::process::id(),
            rand_core::RngCore::next_u64(&mut OsRng)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn lib(&self) -> String {
        self.0.join("library").to_string_lossy().into_owned()
    }
    fn bundle(
        &self,
        file: &str,
        app: &str,
        version: &str,
        html: &str,
        declared: Value,
        key: &SigningKey,
    ) -> String {
        let b = sign_bundle(
            html,
            StatementInput {
                app_id: app.into(),
                name: "Notes".into(),
                version: version.into(),
                declared: declared.as_array().unwrap().clone(),
                issued_at: 1_700_000_000,
            },
            key,
            None,
        )
        .unwrap();
        let p = self.0.join(file);
        std::fs::write(&p, serde_json::to_string(&b).unwrap()).unwrap();
        p.to_string_lossy().into_owned()
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn page(n: u32) -> String {
    format!("<title>Notes</title><script>localStorage.x={n}</script>")
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

fn list_json(lib: &str) -> Value {
    let o = sanctum(&["list", "--library", lib, "--json"]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    json_of(&o)
}

// ── add ───────────────────────────────────────────────────────────────────────

#[test]
fn an_unknown_signer_is_refused_unless_allowed_and_a_refusal_creates_nothing() {
    let t = Tmp::new("add-unanchored");
    let key = SigningKey::generate(&mut OsRng);
    let f = t.bundle(
        "n.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &key,
    );

    let o = sanctum(&["add", &f, "--library", &t.lib()]);
    assert_eq!(o.code, EXIT_CHECK_FAILED, "{o:?}");
    assert!(o.stdout.contains("not a trusted publisher"), "{o:?}");
    assert!(
        !Path::new(&t.lib()).exists(),
        "a refused add made a library"
    );

    let ok = sanctum(&[
        "add",
        &f,
        "--library",
        &t.lib(),
        "--allow-unanchored",
        "--json",
    ]);
    assert_eq!(ok.code, EXIT_OK, "{ok:?}");
    let j = json_of(&ok);
    assert_eq!(j["ok"], true);
    assert_eq!(j["new_tool"], true);
    assert_eq!(j["app_id"], APP);
    assert_eq!(j["version"], "1.0.0");
    assert_eq!(j["publisher"]["trust"], "unknown_signer");
    assert_eq!(j["publisher"]["key"], key_id(&key.verifying_key()));

    // Stored where the app stores it: the database and the content-addressed file.
    let sha = j["checksum"]
        .as_str()
        .unwrap()
        .trim_start_matches("sha256:");
    let tool = j["tool_id"].as_str().unwrap();
    let lib = Path::new(&t.lib()).to_path_buf();
    assert!(lib.join("sanctum.db").is_file());
    let stored = lib.join("tools").join(tool).join("versions").join(sha);
    assert_eq!(
        std::fs::read_to_string(stored.join("index.html")).unwrap(),
        page(1)
    );
    assert!(stored.join("manifest.json").is_file());
}

#[test]
fn a_published_enigma_bundle_installs_as_verified() {
    let t = Tmp::new("add-enigma");
    let o = sanctum(&[
        "add",
        &published("sh.enigma.shamir"),
        "--library",
        &t.lib(),
        "--json",
    ]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    let j = json_of(&o);
    assert_eq!(j["app_id"], "sh.enigma.shamir");
    assert_eq!(j["publisher"]["trust"], "verified");
    assert_eq!(j["publisher"]["name"], "Enigma Technologies Solutions");

    let text = sanctum(&[
        "add",
        &published("sh.enigma.otp-vault"),
        "--library",
        &t.lib(),
    ]);
    assert_eq!(text.code, EXIT_OK, "{text:?}");
    assert!(text.stdout.starts_with("Added "), "{text:?}");
    assert!(text
        .stdout
        .contains("signed by  Enigma Technologies Solutions (trusted publisher)"));
    assert!(text.stdout.contains("It has no approvals"));
}

#[test]
fn adding_the_same_bundle_again_succeeds_and_changes_nothing() {
    let t = Tmp::new("add-twice");
    let key = SigningKey::generate(&mut OsRng);
    let f = t.bundle(
        "n.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &key,
    );
    let first = json_of(&sanctum(&[
        "add",
        &f,
        "--library",
        &t.lib(),
        "--allow-unanchored",
        "--json",
    ]));
    let again = sanctum(&[
        "add",
        &f,
        "--library",
        &t.lib(),
        "--allow-unanchored",
        "--json",
    ]);
    assert_eq!(again.code, EXIT_OK, "{again:?}");
    let again = json_of(&again);
    assert_eq!(again["new_tool"], false);
    assert_eq!(again["tool_id"], first["tool_id"]);
    let l = list_json(&t.lib());
    assert_eq!(l["tools"].as_array().unwrap().len(), 1);
    assert_eq!(l["tools"][0]["version_count"], 1);
}

#[test]
fn an_update_keeps_the_tool_and_a_downgrade_is_refused() {
    let t = Tmp::new("add-update");
    let key = SigningKey::generate(&mut OsRng);
    let v1 = t.bundle(
        "1.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &key,
    );
    let v2 = t.bundle(
        "2.sanctum",
        APP,
        "1.1.0",
        &page(2),
        json!(["storage"]),
        &key,
    );
    let lib = t.lib();
    let a = json_of(&sanctum(&[
        "add",
        &v2,
        "--library",
        &lib,
        "--allow-unanchored",
        "--json",
    ]));

    let down = sanctum(&["add", &v1, "--library", &lib, "--allow-unanchored"]);
    assert_eq!(down.code, EXIT_CHECK_FAILED, "{down:?}");
    assert!(
        down.stdout.contains("cannot move an app backwards"),
        "{down:?}"
    );

    let t2 = Tmp::new("add-update2");
    let lib2 = t2.lib();
    json_of(&sanctum(&[
        "add",
        &v1,
        "--library",
        &lib2,
        "--allow-unanchored",
        "--json",
    ]));
    let up = sanctum(&["add", &v2, "--library", &lib2, "--allow-unanchored"]);
    assert_eq!(up.code, EXIT_OK, "{up:?}");
    assert!(up.stdout.starts_with("Updated Notes 1.1.0"), "{up:?}");
    let l = list_json(&lib2);
    assert_eq!(l["tools"].as_array().unwrap().len(), 1);
    assert_eq!(l["tools"][0]["version"], "1.1.0");
    assert_eq!(l["tools"][0]["version_count"], 2);
    assert_ne!(l["tools"][0]["tool_id"], a["tool_id"]);
}

#[test]
fn a_bundle_that_uses_more_than_it_declares_is_refused() {
    let t = Tmp::new("add-undeclared");
    let key = SigningKey::generate(&mut OsRng);
    let cam =
        "<title>Notes</title><script>navigator.mediaDevices.getUserMedia({video:true})</script>";
    let f = t.bundle("n.sanctum", APP, "1.0.0", cam, json!(["storage"]), &key);
    let o = sanctum(&[
        "add",
        &f,
        "--library",
        &t.lib(),
        "--allow-unanchored",
        "--json",
    ]);
    assert_eq!(o.code, EXIT_CHECK_FAILED, "{o:?}");
    let j = json_of(&o);
    assert_eq!(j["ok"], false);
    assert!(
        j["error"].as_str().unwrap().contains("did not declare"),
        "{j}"
    );
    // The library was opened for this check, and holds nothing.
    assert_eq!(list_json(&t.lib())["tools"], json!([]));
}

#[test]
fn an_altered_bundle_is_refused_before_any_library_is_made() {
    let t = Tmp::new("add-altered");
    let key = SigningKey::generate(&mut OsRng);
    let f = t.bundle(
        "n.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &key,
    );
    let mut b: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    b["html"] = json!(page(9));
    std::fs::write(&f, b.to_string()).unwrap();
    let o = sanctum(&["add", &f, "--library", &t.lib(), "--allow-unanchored"]);
    assert_eq!(o.code, EXIT_CHECK_FAILED, "{o:?}");
    assert!(o.stdout.starts_with("NOT INSTALLED"), "{o:?}");
    assert!(!Path::new(&t.lib()).exists());
}

// ── The publisher pin ─────────────────────────────────────────────────────────

#[test]
fn an_update_signed_by_another_key_is_refused_and_names_both_keys() {
    let t = Tmp::new("pin");
    let lib = t.lib();
    let o = sanctum(&[
        "add",
        &published("sh.enigma.hash-check"),
        "--library",
        &lib,
        "--json",
    ]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    let enigma_key = json_of(&o)["publisher"]["key"]
        .as_str()
        .unwrap()
        .to_string();

    let other = SigningKey::generate(&mut OsRng);
    let other_key = key_id(&other.verifying_key());
    let f = t.bundle(
        "x.sanctum",
        "sh.enigma.hash-check",
        "9.0.0",
        "<title>Hash check</title>",
        json!([]),
        &other,
    );
    let r = sanctum(&["add", &f, "--library", &lib, "--allow-unanchored"]);
    assert_eq!(r.code, EXIT_CHECK_FAILED, "{r:?}");
    assert!(r.stdout.contains(&enigma_key), "{r:?}");
    assert!(r.stdout.contains(&other_key), "{r:?}");
    assert!(r.stdout.contains("Enigma Technologies Solutions"), "{r:?}");
    assert!(r.stdout.contains("an unknown publisher"), "{r:?}");
    assert!(r
        .stdout
        .contains(&format!("--replace-publisher {other_key}")));

    let j = sanctum(&["add", &f, "--library", &lib, "--allow-unanchored", "--json"]);
    let j = json_of(&j);
    assert_eq!(j["code"], "publisher_changed");
    assert_eq!(j["publisher_change"]["installedKey"], enigma_key.as_str());
    assert_eq!(j["publisher_change"]["newKey"], other_key.as_str());

    // Nothing changed.
    let l = list_json(&lib);
    assert_eq!(l["tools"][0]["publisher"]["key"], enigma_key.as_str());
    assert_eq!(l["tools"][0]["version_count"], 1);
}

#[test]
fn replacing_the_publisher_needs_the_new_key_and_clears_approvals() {
    let t = Tmp::new("replace");
    let lib = t.lib();
    let old = SigningKey::generate(&mut OsRng);
    let new = SigningKey::generate(&mut OsRng);
    let v1 = t.bundle(
        "1.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &old,
    );
    let v2 = t.bundle(
        "2.sanctum",
        APP,
        "1.1.0",
        &page(2),
        json!(["storage"]),
        &new,
    );
    let first = json_of(&sanctum(&[
        "add",
        &v1,
        "--library",
        &lib,
        "--allow-unanchored",
        "--json",
    ]));
    let tool = first["tool_id"].as_str().unwrap().to_string();

    // The user approved storage for the old publisher's tool.
    rt().block_on(async {
        let pool = sanctum_library::open_or_create(Path::new(&lib))
            .await
            .unwrap();
        sqlx::query("UPDATE tools SET approvals = '[\"storage\"]' WHERE id = $1")
            .bind(&tool)
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
    });
    assert_eq!(list_json(&lib)["tools"][0]["approvals"], json!(["storage"]));

    // Naming the old key, or a malformed one, is a usage error and changes nothing.
    let old_key = key_id(&old.verifying_key());
    let wrong = sanctum(&[
        "add",
        &v2,
        "--library",
        &lib,
        "--allow-unanchored",
        "--replace-publisher",
        &old_key,
    ]);
    assert_eq!(wrong.code, EXIT_USAGE, "{wrong:?}");
    assert!(wrong.stderr.contains("is signed by key"), "{wrong:?}");
    let bad = sanctum(&[
        "add",
        &v2,
        "--library",
        &lib,
        "--allow-unanchored",
        "--replace-publisher",
        "nope",
    ]);
    assert_eq!(bad.code, EXIT_USAGE, "{bad:?}");
    assert_eq!(list_json(&lib)["tools"][0]["version"], "1.0.0");

    let new_key = key_id(&new.verifying_key());
    let ok = sanctum(&[
        "add",
        &v2,
        "--library",
        &lib,
        "--allow-unanchored",
        "--replace-publisher",
        &new_key,
        "--json",
    ]);
    assert_eq!(ok.code, EXIT_OK, "{ok:?}");
    let j = json_of(&ok);
    assert_eq!(
        j["tool_id"],
        tool.as_str(),
        "the tool keeps its id, and so its data"
    );
    assert!(
        j["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("You replaced the publisher")),
        "{j}"
    );
    let l = list_json(&lib);
    assert_eq!(l["tools"][0]["approvals"], json!([]));
    assert_eq!(l["tools"][0]["publisher"]["key"], new_key.as_str());
    assert_eq!(l["tools"][0]["version"], "1.1.0");
}

// ── list ──────────────────────────────────────────────────────────────────────

#[test]
fn list_shows_signed_and_loose_tools() {
    let t = Tmp::new("list");
    let lib = t.lib();
    assert_eq!(
        sanctum(&["add", &published("sh.enigma.shamir"), "--library", &lib]).code,
        0
    );
    // A tool added in the app from a loose file.
    rt().block_on(async {
        let pool = sanctum_library::open_or_create(Path::new(&lib))
            .await
            .unwrap();
        sanctum_library::ingest::ingest_html_inner(
            &pool,
            Path::new(&lib),
            "<title>Scratch</title><p>hi</p>",
            None,
        )
        .await
        .unwrap();
        pool.close().await;
    });

    let o = sanctum(&["list", "--library", &lib]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    assert!(
        o.stdout.starts_with(&format!("Library: {lib}\n\nNAME")),
        "{o:?}"
    );
    let shamir = o
        .stdout
        .lines()
        .find(|l| l.contains("sh.enigma.shamir"))
        .unwrap();
    assert!(shamir.contains("Enigma Technologies Solutions"), "{shamir}");
    let scratch = o.stdout.lines().find(|l| l.starts_with("Scratch")).unwrap();
    assert!(
        scratch.contains("v1") && scratch.contains("not signed"),
        "{scratch}"
    );

    let j = list_json(&lib);
    let tools = j["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 2);
    let loose = tools.iter().find(|t| t["name"] == "Scratch").unwrap();
    assert_eq!(loose["publisher"], Value::Null);
    assert_eq!(loose["app_id"], Value::Null);
    let signed = tools
        .iter()
        .find(|t| t["app_id"] == "sh.enigma.shamir")
        .unwrap();
    assert_eq!(signed["publisher"]["trust"], "verified");
}

#[test]
fn list_needs_a_library_and_creates_none() {
    let t = Tmp::new("list-missing");
    let o = sanctum(&["list", "--library", &t.lib()]);
    assert_eq!(o.code, EXIT_USAGE, "{o:?}");
    assert!(o.stderr.contains("no Sanctum library"), "{o:?}");
    assert!(!Path::new(&t.lib()).exists());

    rt().block_on(async {
        let pool = sanctum_library::open_or_create(Path::new(&t.lib()))
            .await
            .unwrap();
        pool.close().await;
    });
    let empty = sanctum(&["list", "--library", &t.lib()]);
    assert_eq!(empty.code, EXIT_OK, "{empty:?}");
    assert_eq!(empty.stdout, format!("No tools in {}\n", t.lib()));
}

// ── Arguments and the library folder ──────────────────────────────────────────

#[test]
fn add_and_list_check_their_arguments() {
    let t = Tmp::new("args");
    let lib = t.lib();
    let key = SigningKey::generate(&mut OsRng);
    let f = t.bundle(
        "n.sanctum",
        APP,
        "1.0.0",
        &page(1),
        json!(["storage"]),
        &key,
    );
    let html = t.0.join("a.html");
    std::fs::write(&html, page(1)).unwrap();

    // add trusts only the built-in keys, and its clock is the real one.
    let anchor = format!("{}=Example", key_id(&key.verifying_key()));
    for extra in [["--anchor", anchor.as_str()], ["--now", "1"]] {
        let o = sanctum(&["add", &f, "--library", &lib, extra[0], extra[1]]);
        assert_eq!(o.code, EXIT_USAGE, "{o:?}");
        assert!(o.stderr.contains("does not apply"), "{o:?}");
    }
    assert_eq!(sanctum(&["add", "--library", &lib]).code, EXIT_USAGE);
    assert_eq!(
        sanctum(&["add", html.to_str().unwrap(), "--library", &lib]).code,
        EXIT_USAGE
    );
    assert_eq!(sanctum(&["add", &f, "--library"]).code, EXIT_USAGE);
    assert_eq!(sanctum(&["add", &f, "--library", ""]).code, EXIT_USAGE);
    assert_eq!(sanctum(&["list", &f, "--library", &lib]).code, EXIT_USAGE);
    assert_eq!(
        sanctum(&["list", "--library", &lib, "--allow-unanchored"]).code,
        EXIT_USAGE
    );
    assert!(!Path::new(&lib).exists());
}

#[test]
fn the_library_is_the_flag_then_the_environment_then_the_app_folder() {
    let def = Some(PathBuf::from("/default"));
    assert_eq!(
        library_dir(Some("/flag"), Some("/env".into()), def.clone()).unwrap(),
        PathBuf::from("/flag")
    );
    assert_eq!(
        library_dir(None, Some("/env".into()), def.clone()).unwrap(),
        PathBuf::from("/env")
    );
    assert_eq!(
        library_dir(None, Some("".into()), def.clone()).unwrap(),
        PathBuf::from("/default")
    );
    assert_eq!(
        library_dir(None, None, def).unwrap(),
        PathBuf::from("/default")
    );
    assert!(library_dir(None, None, None).is_err());
}

#[test]
fn the_default_folder_is_the_apps() {
    let d = sanctum_library::default_dir().expect("a data folder on this machine");
    assert!(d.ends_with("sh.enigma.sanctum"), "{}", d.display());
    #[cfg(target_os = "macos")]
    assert!(d.ends_with("Library/Application Support/sh.enigma.sanctum"));
}
