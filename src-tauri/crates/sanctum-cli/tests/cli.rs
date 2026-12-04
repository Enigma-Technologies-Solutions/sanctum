// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! The CLI against real files: the bundles published in web/registry/v1/bundles, and
//! bundles signed here with throwaway keys.

use std::path::{Path, PathBuf};

use ed25519_dalek::SigningKey;
use rand_core::OsRng;
use sanctum_bundle::{key_id, sign_bundle, StatementInput};
use sanctum_cli::{run, Outcome, EXIT_CHECK_FAILED, EXIT_OK, EXIT_USAGE};
use serde_json::{json, Value};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn published(app: &str) -> String {
    let dir = repo().join("web/registry/v1/bundles");
    let f = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(&format!("{app}-"))
        })
        .unwrap_or_else(|| panic!("no published bundle for {app}"));
    f.to_string_lossy().into_owned()
}

fn sanctum(args: &[&str]) -> Outcome {
    run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

fn json_of(o: &Outcome) -> Value {
    serde_json::from_str(&o.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", o.stdout))
}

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
    fn write(&self, name: &str, body: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_string_lossy().into_owned()
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const STORAGE_PAGE: &str = "<title>Notes</title><script>localStorage.x=1</script>";
const CAMERA_PAGE: &str =
    "<title>Notes</title><script>localStorage.x=1;navigator.mediaDevices.getUserMedia({video:true})</script>";

fn signed(html: &str, declared: Value, key: &SigningKey) -> String {
    let b = sign_bundle(
        html,
        StatementInput {
            app_id: "com.example.notes".into(),
            name: "Notes".into(),
            version: "1.0.0".into(),
            declared: declared.as_array().unwrap().clone(),
            issued_at: 1_700_000_000,
        },
        key,
        None,
    )
    .unwrap();
    serde_json::to_string(&b).unwrap()
}

// ── General ───────────────────────────────────────────────────────────────────

#[test]
fn no_command_and_unknown_commands_are_usage_errors() {
    assert_eq!(sanctum(&[]).code, EXIT_USAGE);
    let o = sanctum(&["frobnicate"]);
    assert_eq!(o.code, EXIT_USAGE);
    assert!(o.stderr.contains("unknown command frobnicate"));
}

#[test]
fn version_and_help_print_to_stdout() {
    let v = sanctum(&["--version"]);
    assert_eq!(v.code, EXIT_OK);
    assert!(v.stdout.starts_with("sanctum "));
    let h = sanctum(&["scan", "--help"]);
    assert_eq!(h.code, EXIT_OK);
    assert!(h.stdout.contains("sanctum verify"));
}

#[test]
fn options_are_checked_per_command() {
    let t = Tmp::new("opts");
    let f = t.write("a.html", STORAGE_PAGE);
    let o = sanctum(&["scan", &f, "--allow-unanchored"]);
    assert_eq!(o.code, EXIT_USAGE);
    assert!(o.stderr.contains("does not apply"));
    assert_eq!(sanctum(&["scan", &f, "--nope"]).code, EXIT_USAGE);
    assert_eq!(sanctum(&["scan", &f, "--declared"]).code, EXIT_USAGE);
}

// ── scan ──────────────────────────────────────────────────────────────────────

#[test]
fn scan_lists_what_a_file_uses() {
    let t = Tmp::new("scan");
    let f = t.write(
        "a.html",
        "<title>Weather</title><script>fetch('https://api.example.com/x');localStorage.a=1</script>",
    );
    let o = sanctum(&["scan", &f, "--json"]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    let j = json_of(&o);
    assert_eq!(j["name"], "Weather");
    assert_eq!(j["bundle"], false);
    assert_eq!(
        j["capabilities"],
        json!(["storage", {"net": ["api.example.com"]}])
    );
    assert!(j["checksum"].as_str().unwrap().starts_with("sha256:"));
    assert!(j.get("undeclared").is_none());

    let text = sanctum(&["scan", &f]);
    assert!(text.stdout.contains("contact: api.example.com"));
}

#[test]
fn a_page_that_uses_nothing_says_so() {
    let t = Tmp::new("plain");
    let f = t.write("a.html", "<title>Hi</title><p>hello</p>");
    let o = sanctum(&["scan", &f]);
    assert_eq!(o.code, EXIT_OK);
    assert!(o.stdout.contains("nothing beyond showing HTML"));
}

#[test]
fn scan_against_a_declaration_fails_on_anything_undeclared() {
    let t = Tmp::new("decl");
    let f = t.write("a.html", CAMERA_PAGE);

    let ok = sanctum(&[
        "scan",
        &f,
        "--declared",
        r#"["storage","camera","microphone"]"#,
    ]);
    assert_eq!(ok.code, EXIT_OK, "{ok:?}");

    let bad = sanctum(&["scan", &f, "--declared", r#"["storage"]"#, "--json"]);
    assert_eq!(bad.code, EXIT_CHECK_FAILED);
    let j = json_of(&bad);
    assert_eq!(j["ok"], false);
    assert_eq!(j["undeclared"].as_array().unwrap().len(), 2);

    // The declaration can also come from a file.
    let d = t.write("declared.json", r#"["storage","camera","microphone"]"#);
    assert_eq!(sanctum(&["scan", &f, "--declared", &d]).code, EXIT_OK);
}

#[test]
fn a_declaration_sanctum_does_not_understand_is_refused() {
    let t = Tmp::new("baddecl");
    let f = t.write("a.html", STORAGE_PAGE);
    assert_eq!(
        sanctum(&["scan", &f, "--declared", r#"["teleport"]"#]).code,
        EXIT_USAGE
    );
    assert_eq!(
        sanctum(&["scan", &f, "--declared", r#"{"a":1}"#]).code,
        EXIT_USAGE
    );
}

#[test]
fn scan_against_a_baseline_catches_a_release_that_asks_for_more() {
    let t = Tmp::new("base");
    let old = t.write("old.html", STORAGE_PAGE);
    let new = t.write("new.html", CAMERA_PAGE);
    let same = sanctum(&["scan", &old, "--baseline", &old]);
    assert_eq!(same.code, EXIT_OK);
    let wider = sanctum(&["scan", &new, "--baseline", &old]);
    assert_eq!(wider.code, EXIT_CHECK_FAILED);
    assert!(wider.stdout.contains("Not covered by the baseline"));
    // Asking for less is fine.
    assert_eq!(sanctum(&["scan", &old, "--baseline", &new]).code, EXIT_OK);
}

#[test]
fn a_new_network_host_widens_the_screen() {
    let t = Tmp::new("hosts");
    let old = t.write(
        "old.html",
        "<script>fetch('https://a.example.com/')</script>",
    );
    let new = t.write(
        "new.html",
        "<script>fetch('https://a.example.com/');fetch('https://b.example.com/')</script>",
    );
    let o = sanctum(&["scan", &new, "--baseline", &old, "--json"]);
    assert_eq!(o.code, EXIT_CHECK_FAILED);
    assert!(json_of(&o)["undeclared"][0]
        .as_str()
        .unwrap()
        .contains("b.example.com"));
}

#[test]
fn declared_and_baseline_together_are_refused() {
    let t = Tmp::new("both");
    let f = t.write("a.html", STORAGE_PAGE);
    let o = sanctum(&["scan", &f, "--declared", "[]", "--baseline", &f]);
    assert_eq!(o.code, EXIT_USAGE);
}

#[test]
fn scan_reads_the_html_inside_a_bundle() {
    let o = sanctum(&["scan", &published("sh.enigma.otp-vault"), "--json"]);
    assert_eq!(o.code, EXIT_OK, "{o:?}");
    let j = json_of(&o);
    assert_eq!(j["bundle"], true);
    assert!(j["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("storage")));
}

#[test]
fn missing_and_non_text_files_are_usage_errors() {
    assert_eq!(sanctum(&["scan", "/no/such/file.html"]).code, EXIT_USAGE);
    let t = Tmp::new("bin");
    let p = t.0.join("x.html");
    std::fs::write(&p, [0xff, 0xfe, 0x00]).unwrap();
    let o = sanctum(&["scan", p.to_str().unwrap()]);
    assert_eq!(o.code, EXIT_USAGE);
    assert!(o.stderr.contains("not UTF-8"));
    assert_eq!(sanctum(&["scan", t.0.to_str().unwrap()]).code, EXIT_USAGE);
}

// ── verify ────────────────────────────────────────────────────────────────────

#[test]
fn every_published_enigma_bundle_verifies_with_the_built_in_anchor() {
    for app in [
        "sh.enigma.hash-check",
        "sh.enigma.otp-vault",
        "sh.enigma.pdf-watermark",
        "sh.enigma.shamir",
    ] {
        // Pinned clock: the test checks the bundles, not that today is inside the certificate.
        let o = sanctum(&["verify", &published(app), "--json", "--now", "1795500000"]);
        assert_eq!(o.code, EXIT_OK, "{app}: {o:?}");
        let j = json_of(&o);
        assert_eq!(j["app_id"], app);
        assert_eq!(j["trust"]["anchored"], true);
        assert_eq!(j["trust"]["publisher"], "Enigma Technologies Solutions");
        assert_eq!(j["undeclared"], json!([]));
    }
}

#[test]
fn a_bundle_signed_by_an_unknown_key_fails_unless_allowed() {
    let key = SigningKey::generate(&mut OsRng);
    let t = Tmp::new("unanchored");
    let f = t.write("n.sanctum", &signed(STORAGE_PAGE, json!(["storage"]), &key));

    let o = sanctum(&["verify", &f]);
    assert_eq!(o.code, EXIT_CHECK_FAILED);
    assert!(o.stdout.contains("not a trusted publisher"));

    let ok = sanctum(&["verify", &f, "--allow-unanchored", "--json"]);
    assert_eq!(ok.code, EXIT_OK, "{ok:?}");
    assert_eq!(json_of(&ok)["trust"]["anchored"], false);

    // Trusting that key as an anchor makes it pass outright.
    let anchor = format!("{}=Example Ltd", key_id(&key.verifying_key()));
    let a = sanctum(&["verify", &f, "--anchor", &anchor, "--json"]);
    assert_eq!(a.code, EXIT_OK, "{a:?}");
    assert_eq!(json_of(&a)["trust"]["publisher"], "Example Ltd");
}

#[test]
fn a_bundle_that_uses_more_than_it_declares_fails() {
    let key = SigningKey::generate(&mut OsRng);
    let t = Tmp::new("undeclared");
    let f = t.write("n.sanctum", &signed(CAMERA_PAGE, json!(["storage"]), &key));
    let o = sanctum(&["verify", &f, "--allow-unanchored", "--json"]);
    assert_eq!(o.code, EXIT_CHECK_FAILED);
    let j = json_of(&o);
    assert_eq!(j["ok"], false);
    assert_eq!(j["undeclared"].as_array().unwrap().len(), 2);
}

#[test]
fn an_altered_bundle_fails() {
    let key = SigningKey::generate(&mut OsRng);
    let mut b: Value =
        serde_json::from_str(&signed(STORAGE_PAGE, json!(["storage"]), &key)).unwrap();
    b["html"] = json!("<title>Notes</title><script>localStorage.x=2</script>");
    let t = Tmp::new("altered");
    let f = t.write("n.sanctum", &b.to_string());
    let o = sanctum(&["verify", &f, "--allow-unanchored"]);
    assert_eq!(o.code, EXIT_CHECK_FAILED);
    assert!(o.stdout.starts_with("NOT VALID"), "{o:?}");
}

#[test]
fn verify_wants_a_bundle_and_a_well_formed_anchor() {
    let t = Tmp::new("verifyargs");
    let html = t.write("a.html", STORAGE_PAGE);
    assert_eq!(sanctum(&["verify", &html]).code, EXIT_USAGE);
    let junk = t.write("j.sanctum", "not json");
    assert_eq!(sanctum(&["verify", &junk]).code, EXIT_USAGE);
    let b = published("sh.enigma.shamir");
    assert_eq!(
        sanctum(&["verify", &b, "--anchor", "nope"]).code,
        EXIT_USAGE
    );
    assert_eq!(
        sanctum(&["verify", &b, "--anchor", "ed25519:bad=X"]).code,
        EXIT_USAGE
    );
    assert_eq!(sanctum(&["verify", &b, "--now", "soon"]).code, EXIT_USAGE);
}
