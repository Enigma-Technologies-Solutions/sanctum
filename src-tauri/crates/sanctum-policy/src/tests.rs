// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

use super::*;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};

const VECTORS: &str = include_str!("../../../../spec/policy/vectors.json");
const A: &str = "1175b0ac0a575996e035ff33543617585d63b2e544d8e493543ce6b3a37adb36";
const B: &str = "7875f67e8c63f256db29e0c76eebeb23f67fd843a0dff8b88dc2750d6bf73079";

fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("spec/policy/vectors.json is JSON")
}

fn hash(name: &str) -> &'static str {
    match name {
        "A" => A,
        "B" => B,
        other => panic!("unknown hash name {other}"),
    }
}

/// A policy object from the vectors, with named hashes filled in.
fn policy_text(v: &Value) -> String {
    v.to_string()
        .replace("sha256:A_UPPER", &format!("sha256:{}", A.to_uppercase()))
        .replace("sha256:A", &format!("sha256:{A}"))
        .replace("sha256:B", &format!("sha256:{B}"))
}

fn state_of(case: &Value) -> PolicyState {
    if case.get("absent").and_then(Value::as_bool) == Some(true) {
        return PolicyState::Absent;
    }
    let text = match (case.get("text"), case.get("policy")) {
        (Some(Value::String(t)), _) => t.clone(),
        (_, Some(p)) => policy_text(p),
        _ => panic!("case without policy or text: {case}"),
    };
    match parse(&text) {
        Ok(p) => PolicyState::active(p, "vector"),
        Err(e) => PolicyState::Invalid(format!("The policy file vector {e}.")),
    }
}

fn side(v: &Value) -> PolicyState {
    match v {
        Value::Null => PolicyState::Absent,
        Value::String(s) if s == "invalid" => {
            PolicyState::Invalid("The policy file x is broken.".into())
        }
        p => match parse(&policy_text(p)) {
            Ok(p) => PolicyState::active(p, "side"),
            Err(e) => panic!("combine side does not parse: {e}"),
        },
    }
}

fn source(name: &str) -> Source {
    Source::ALL
        .into_iter()
        .find(|s| s.as_str() == name)
        .unwrap_or_else(|| panic!("unknown source {name}"))
}

/// Check every verdict the case names against the state.
fn check_verdicts(name: &str, case: &Value, s: &PolicyState) {
    if let Some(add) = case.get("add").and_then(Value::as_object) {
        for (src, want) in add {
            let got = check_add(
                s,
                AddFacts {
                    source: source(src),
                },
            )
            .is_ok();
            assert_eq!(got, want.as_bool().unwrap(), "{name}: add {src}");
        }
    }
    if let Some(run) = case.get("run").and_then(Value::as_object) {
        for (h, want) in run {
            let got = check_run(s, hash(h)).is_ok();
            assert_eq!(got, want.as_bool().unwrap(), "{name}: run {h}");
        }
    }
    if let Some(want) = case.get("create").and_then(Value::as_bool) {
        assert_eq!(create_allowed(s).is_ok(), want, "{name}: create");
    }
}

#[test]
fn every_vector_case_gives_its_verdicts() {
    let v = vectors();
    let cases = v["cases"].as_array().unwrap();
    assert!(cases.len() >= 25, "the vectors lost cases");
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let s = state_of(case);
        let valid = case["valid"].as_bool().unwrap();
        assert_eq!(
            !matches!(s, PolicyState::Invalid(_)),
            valid,
            "{name}: valid? state = {s:?}"
        );
        if !valid {
            // Fail closed: nothing the policy governs is allowed.
            for src in Source::ALL {
                assert!(
                    check_add(&s, AddFacts { source: src }).is_err(),
                    "{name}: add"
                );
            }
            assert!(
                check_run(&s, A).is_err() && check_run(&s, B).is_err(),
                "{name}: run"
            );
            assert!(create_allowed(&s).is_err(), "{name}: create");
            if let Some(want) = case.get("error_contains").and_then(Value::as_str) {
                let PolicyState::Invalid(why) = &s else {
                    unreachable!()
                };
                assert!(why.contains(want), "{name}: {why}");
            }
        }
        check_verdicts(name, case, &s);
    }
}

#[test]
fn every_combine_case_gives_its_verdicts() {
    for case in vectors()["combine"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let s = combine(side(&case["a"]), side(&case["b"]));
        check_verdicts(name, case, &s);
        // Order does not matter.
        let r = combine(side(&case["b"]), side(&case["a"]));
        check_verdicts(name, case, &r);
    }
}

/// Every verdict a state gives, in a fixed order.
fn verdicts(s: &PolicyState) -> Vec<bool> {
    let mut out: Vec<bool> = Source::ALL
        .iter()
        .map(|src| check_add(s, AddFacts { source: *src }).is_ok())
        .collect();
    out.push(check_run(s, A).is_ok());
    out.push(check_run(s, B).is_ok());
    out.push(create_allowed(s).is_ok());
    out
}

#[test]
fn combining_two_sources_is_never_looser_than_either() {
    let v = vectors();
    let mut states: Vec<PolicyState> = v["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(state_of)
        .collect();
    states.push(PolicyState::Absent);
    for a in &states {
        for b in &states {
            let c = verdicts(&combine(a.clone(), b.clone()));
            let (va, vb) = (verdicts(a), verdicts(b));
            for i in 0..c.len() {
                assert!(!c[i] || (va[i] && vb[i]), "check {i} looser: {a:?} + {b:?}");
            }
        }
    }
}

#[test]
fn combined_sources_are_all_named() {
    let a = PolicyState::active(parse(r#"{"schema_version":2}"#).unwrap(), "/one");
    let b = PolicyState::active(parse(r#"{"schema_version":2}"#).unwrap(), "profile");
    let PolicyState::Active { from, .. } = combine(a, b) else {
        panic!()
    };
    assert_eq!(from, vec!["/one".to_string(), "profile".to_string()]);
}

// ── Messages ──────────────────────────────────────────────────────────────────

fn active(text: &str) -> PolicyState {
    PolicyState::active(parse(text).unwrap(), "/p")
}

#[test]
fn refusals_name_the_rule_and_whom_to_ask_but_not_the_list() {
    let s = active(&format!(
        r#"{{"schema_version":2,"allowed_sources":["registry"],"pinned_checksums":["sha256:{A}"],"create":"off"}}"#
    ));
    let e = check_add(
        &s,
        AddFacts {
            source: Source::Html,
        },
    )
    .unwrap_err();
    assert!(
        e.contains("organisation") && e.contains("HTML") && e.contains("IT administrator"),
        "{e}"
    );
    assert!(
        !e.contains("registry"),
        "a refusal must not list what is allowed: {e}"
    );
    let e = create_allowed(&s).unwrap_err();
    assert!(e.contains("turned off by your organisation"), "{e}");
    let e = check_run(&s, B).unwrap_err();
    assert!(e.contains("not on the list") && !e.contains(A), "{e}");
}

#[test]
fn an_empty_source_list_says_nothing_can_be_added() {
    let e = check_add(
        &active(r#"{"schema_version":2,"allowed_sources":[]}"#),
        AddFacts {
            source: Source::Bundle,
        },
    )
    .unwrap_err();
    assert!(
        e.contains("does not allow adding tools on this computer"),
        "{e}"
    );
}

#[test]
fn an_invalid_policy_blocks_with_the_reason() {
    let s = PolicyState::Invalid("The policy file /x is not valid.".into());
    for e in [
        check_run(&s, A).unwrap_err(),
        check_add(
            &s,
            AddFacts {
                source: Source::Registry,
            },
        )
        .unwrap_err(),
        create_allowed(&s).unwrap_err(),
    ] {
        assert!(e.contains("blocked") && e.contains("/x"), "{e}");
    }
}

#[test]
fn a_prefix_or_extension_of_a_pinned_hash_is_not_a_match() {
    let s = active(&format!(
        r#"{{"schema_version":1,"pinned_checksums":["sha256:{A}"]}}"#
    ));
    assert!(check_run(&s, &A[..63]).is_err());
    assert!(check_run(&s, &format!("{A}0")).is_err());
    assert!(check_run(&s, "").is_err());
    assert!(check_run(&s, &A.to_uppercase()).is_ok());
}

// ── Status ────────────────────────────────────────────────────────────────────

#[test]
fn status_reports_what_the_interface_needs() {
    let s = status(&PolicyState::Absent);
    assert!(!s.managed && s.rules.is_empty() && !s.create_off);

    let s = status(&active(&format!(
        r#"{{"schema_version":2,"pinned_checksums":["sha256:{A}"],"allowed_sources":["bundle","registry"],"create":"off"}}"#
    )));
    assert!(s.managed && s.error.is_none() && s.create_off);
    assert_eq!(s.pinned_count, Some(1));
    assert_eq!(s.from, vec!["/p".to_string()]);
    assert_eq!(
        s.rules,
        vec![
            "Only approved tools can open (1 approved version).".to_string(),
            "Tools can only be added from a registry or from a .sanctum file.".to_string(),
            "Building apps (Create) is turned off.".to_string(),
        ]
    );
    let all = s.rules.join(" ");
    assert!(!all.contains(A), "status must not list hashes");

    let s = status(&PolicyState::Invalid("why".into()));
    assert!(s.managed && s.create_off && s.error.as_deref() == Some("why"));

    let s = status(&active(
        r#"{"schema_version":2,"allowed_sources":[],"pinned_checksums":[]}"#,
    ));
    assert_eq!(
        s.rules,
        vec![
            "No tools can open.".to_string(),
            "No tools can be added.".to_string()
        ]
    );
}

#[test]
fn status_serialises_in_camel_case() {
    let v = serde_json::to_value(status(&active(
        r#"{"schema_version":2,"allowed_sources":["html"]}"#,
    )))
    .unwrap();
    for k in [
        "managed",
        "pinnedCount",
        "allowedSources",
        "createOff",
        "rules",
        "from",
        "error",
    ] {
        assert!(v.get(k).is_some(), "missing {k}");
    }
    assert_eq!(v["allowedSources"], serde_json::json!(["html"]));
}

// ── Reading files ─────────────────────────────────────────────────────────────

fn tmp(name: &str, body: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "sanctum-policy-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

#[test]
fn a_missing_file_is_absent_not_invalid() {
    let p = tmp("x", "").with_file_name("nope.json");
    assert_eq!(load_from(&p, false), PolicyState::Absent);
}

#[test]
fn a_broken_file_is_invalid_and_names_the_file() {
    let p = tmp("policy.json", "{ nope");
    match load_from(&p, false) {
        PolicyState::Invalid(why) => assert!(why.contains(&p.display().to_string()), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[test]
fn a_good_file_loads_and_records_where_it_came_from() {
    let p = tmp("policy.json", r#"{"schema_version":2,"create":"off"}"#);
    match load_from(&p, false) {
        PolicyState::Active { policy, from } => {
            assert_eq!(policy.create, Some(CreateRule::Off));
            assert_eq!(from, vec![p.display().to_string()]);
        }
        other => panic!("expected Active, got {other:?}"),
    }
}

#[test]
fn a_directory_is_invalid() {
    let p = tmp("policy.json", "x");
    assert!(matches!(
        load_from(p.parent().unwrap(), false),
        PolicyState::Invalid(_)
    ));
}

#[test]
fn a_file_over_a_mebibyte_is_invalid() {
    let p = tmp("policy.json", &" ".repeat(1024 * 1024 + 1));
    match load_from(&p, false) {
        PolicyState::Invalid(why) => assert!(why.contains("too large"), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_is_invalid() {
    let target = tmp("real.json", r#"{"schema_version":1}"#);
    let link = target.with_file_name("policy.json");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(matches!(load_from(&link, false), PolicyState::Invalid(_)));
}

#[cfg(unix)]
#[test]
fn a_file_the_user_owns_is_rejected_when_admin_ownership_is_required() {
    use std::os::unix::fs::MetadataExt;
    let p = tmp("policy.json", r#"{"schema_version":1}"#);
    if std::fs::metadata(&p).unwrap().uid() == 0 {
        return; // running as root: the file is root-owned, nothing to reject
    }
    match load_from(&p, true) {
        PolicyState::Invalid(why) => assert!(why.contains("not owned by root"), "{why}"),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

#[cfg(unix)]
#[test]
fn ownership_rule() {
    assert_eq!(ownership_problem(0, 0o644), None);
    assert_eq!(ownership_problem(0, 0o600), None);
    assert!(ownership_problem(501, 0o644)
        .unwrap()
        .contains("not owned by root"));
    assert!(ownership_problem(0, 0o664).unwrap().contains("writable"));
    assert!(ownership_problem(0, 0o646).unwrap().contains("writable"));
    assert!(ownership_problem(0, 0o666).is_some());
}

#[test]
fn the_location_cannot_be_moved_by_the_environment() {
    // A setting the user controls is not a policy: nothing in this crate reads one.
    let src = include_str!("lib.rs");
    assert!(
        !src.contains("env::var(\"SANCTUM"),
        "policy path must not come from the environment"
    );
    assert!(!src.contains("SANCTUM_POLICY"), "no override variable");
}
