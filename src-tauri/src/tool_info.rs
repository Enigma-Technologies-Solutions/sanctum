// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! `window.sanctum`, the one global Sanctum puts in a tool's page (issue #7, docs/tool-info.md).
//!
//! Every tool window, drafts included, gets `sanctum.tool`: what Sanctum recorded about the page
//! that is running. It is read-only and grants nothing. The values are fixed by Rust when the
//! window is built, from the same snapshot the window's policy was built from, and they reach the
//! page as data: one JSON string literal handed to `JSON.parse`, so nothing stored in the database
//! can become code. There is no request and no IPC behind it.
//!
//! A tool whose user approved smart card access also gets `sanctum.smartcard`, the card bridge.
//! It is the only part of `window.sanctum` that does anything, and every check it relies on lives
//! in Rust (`crate::smartcard`).
//!
//! What `sanctum.tool` is not: proof. It runs in the page's own JavaScript, and any page, in
//! Sanctum or in a browser, can draw "verified". The window title Sanctum sets is the only thing
//! the user can trust, and a server must not trust values a tool sends it.

use serde::Serialize;

use crate::models::{DetectedCapability, ProvenanceRecord};

/// `sanctum.tool`. Field names are the page's API: renaming one breaks tools.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolInfo {
    /// `sha256:<hex>` of the bytes being served, as Sanctum just hashed them.
    pub checksum: String,
    /// The approvals this window enforces, in the manifest's shape (`"storage"`,
    /// `{"net": […]}`, `{"smartcard": […]}`). Empty for a draft.
    pub approved: Vec<DetectedCapability>,
    /// The signature recorded for this version, or `null` for a page that was pasted, opened
    /// from a file, written by an agent, or is a draft.
    pub signed: Option<SignedInfo>,
}

/// `sanctum.tool.signed`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SignedInfo {
    /// The signing key, `ed25519:…`.
    pub publisher: String,
    /// The publisher's name, only when the key is tied to a trust anchor.
    pub name: Option<String>,
    /// `verified` (anchored) or `unknown_signer` (a valid signature nothing vouches for).
    pub trust: String,
    /// The signed app id.
    pub app: String,
    /// The publisher's version string from the signed statement.
    pub version: String,
}

impl ToolInfo {
    /// A library tool. `sha` is the hex hash that was just verified against the file on disk.
    pub fn for_tool(
        sha: &str,
        approved: &[DetectedCapability],
        provenance: Option<&ProvenanceRecord>,
    ) -> Self {
        ToolInfo {
            checksum: format!("sha256:{sha}"),
            approved: approved.to_vec(),
            signed: provenance.map(|p| SignedInfo {
                publisher: p.publisher_key.clone(),
                // A name is shown only for an anchored key. The install path already stores
                // none otherwise; this keeps a stray row from naming an unvouched key.
                name: if p.trust == "verified" {
                    p.publisher_name.clone()
                } else {
                    None
                },
                trust: p.trust.clone(),
                app: p.app_id.clone(),
                version: p.version.clone(),
            }),
        }
    }

    /// A draft: nothing approved, nothing signed.
    pub fn for_draft(sha: &str) -> Self {
        ToolInfo {
            checksum: format!("sha256:{sha}"),
            approved: Vec::new(),
            signed: None,
        }
    }
}

/// The card bridge, as the body of a function that receives `call`. A thin wrapper over
/// same-origin fetches to the `__sanctum/v1` endpoints served by the custom protocol handler;
/// anything defined here can be reimplemented by the page, so it enforces nothing.
const SMARTCARD_BRIDGE: &str = r#"
  const BASE = '/__sanctum/v1/';

  async function call(op, params) {
    const qs = new URLSearchParams(params || {}).toString();
    const res = await fetch(BASE + op + (qs ? '?' + qs : ''), { cache: 'no-store' });
    let body = null;
    try { body = await res.json(); } catch (_) {}
    if (!res.ok) {
      throw new Error((body && body.error) || ('Sanctum refused the request (' + res.status + ')'));
    }
    if (!body) throw new Error('Sanctum bridge returned a malformed response');
    return body;
  }

  function makeSession(info) {
    const id = info.session;
    return Object.freeze({
      id: id,
      reader: info.reader,
      atr: info.atr,
      // Select an applet by AID. Refused unless the user approved that AID.
      select: function (aid) { return call('select', { session: id, aid: aid }); },
      // Send one command APDU as hex. Resolves to { sw, data, ok }.
      transmit: function (apdu) { return call('transmit', { session: id, apdu: apdu }); },
      close: function () { return call('close', { session: id }); },
    });
  }

  api.smartcard = Object.freeze({
    listReaders: async function () { return (await call('readers')).readers; },
    open: async function (reader) { return makeSession(await call('open', { reader: reader })); },
  });
"#;

/// The JSON of `info` as a JavaScript string literal. JSON strings are JavaScript string literals;
/// U+2028 and U+2029 are escaped as well, for engines older than ES2019 that end a line there.
fn json_string_literal(info: &ToolInfo) -> String {
    let json = serde_json::to_string(info).expect("ToolInfo serialises");
    serde_json::to_string(&json)
        .expect("a string serialises")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// The initialization script that defines `window.sanctum` for one window. It runs before the
/// page's HTML is parsed, after `BLOCK_TAURI_IPC`.
pub fn sanctum_global_script(info: &ToolInfo, smartcard: bool) -> String {
    let mut s = String::from(
        "\n(function () {\n  'use strict';\n\
         function deepFreeze(o) {\n\
         \x20   if (o && typeof o === 'object' && !Object.isFrozen(o)) {\n\
         \x20     Object.freeze(o);\n\
         \x20     Object.getOwnPropertyNames(o).forEach(function (k) { deepFreeze(o[k]); });\n\
         \x20   }\n\
         \x20   return o;\n\
         \x20 }\n\
         \x20 const api = {};\n\
         \x20 // Data, not code: one string literal, parsed as JSON.\n\
         \x20 api.tool = deepFreeze(JSON.parse(",
    );
    s.push_str(&json_string_literal(info));
    s.push_str("));\n");
    if smartcard {
        s.push_str(SMARTCARD_BRIDGE);
    }
    s.push_str(
        "  Object.defineProperty(window, 'sanctum', {\n\
         \x20   value: Object.freeze(api),\n\
         \x20   writable: false,\n\
         \x20   configurable: false,\n\
         \x20   enumerable: true,\n\
         \x20 });\n\
         })();\n",
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CapabilityFeature, NetCapability, SmartcardCapability};

    fn provenance(trust: &str, name: Option<&str>) -> ProvenanceRecord {
        ProvenanceRecord {
            version_id: "ab".repeat(32),
            app_id: "io.example.app".into(),
            publisher_key: "ed25519:GmNzEGh_57SWBOBLNV7kEnhykqoCkcCCMAnbkh0IVHY".into(),
            publisher_name: name.map(Into::into),
            trust: trust.into(),
            name: "Example".into(),
            version: "1.2.0".into(),
            issued_at: 1,
            installed_at: 2,
        }
    }

    /// The `JSON.parse` argument, decoded back to a value.
    fn embedded(script: &str) -> serde_json::Value {
        let start = script.find("JSON.parse(").unwrap() + "JSON.parse(".len();
        let end = script[start..].find("));\n").unwrap() + start;
        let literal: String = serde_json::from_str(&script[start..end]).expect("a string literal");
        serde_json::from_str(&literal).expect("JSON inside it")
    }

    #[test]
    fn the_page_sees_exactly_the_documented_shape() {
        let info = ToolInfo::for_tool(
            &"3a".repeat(32),
            &[
                DetectedCapability::Feature(CapabilityFeature::Storage),
                DetectedCapability::Net(NetCapability {
                    net: vec!["api.example.com".into()],
                }),
                DetectedCapability::Smartcard(SmartcardCapability {
                    smartcard: vec!["a0000006472f0001".into()],
                }),
            ],
            Some(&provenance("verified", Some("Example Ltd"))),
        );
        let v = embedded(&sanctum_global_script(&info, false));
        assert_eq!(
            v,
            serde_json::json!({
                "checksum": format!("sha256:{}", "3a".repeat(32)),
                "approved": ["storage", {"net": ["api.example.com"]}, {"smartcard": ["a0000006472f0001"]}],
                "signed": {
                    "publisher": "ed25519:GmNzEGh_57SWBOBLNV7kEnhykqoCkcCCMAnbkh0IVHY",
                    "name": "Example Ltd",
                    "trust": "verified",
                    "app": "io.example.app",
                    "version": "1.2.0"
                }
            })
        );
    }

    #[test]
    fn an_unsigned_tool_reports_null() {
        let v = embedded(&sanctum_global_script(
            &ToolInfo::for_tool("00", &[], None),
            false,
        ));
        assert_eq!(v["signed"], serde_json::Value::Null);
        assert_eq!(v["approved"], serde_json::json!([]));
    }

    #[test]
    fn an_unanchored_key_is_never_named() {
        let p = provenance("unknown_signer", Some("Claims To Be Someone"));
        let info = ToolInfo::for_tool("00", &[], Some(&p));
        let signed = info.signed.unwrap();
        assert_eq!(signed.trust, "unknown_signer");
        assert_eq!(signed.name, None);
    }

    #[test]
    fn a_draft_has_nothing_approved_and_nothing_signed() {
        let info = ToolInfo::for_draft("cd");
        assert_eq!(info.checksum, "sha256:cd");
        assert!(info.approved.is_empty());
        assert!(info.signed.is_none());
    }

    /// Threat-model line 6: values from the database are data. A crafted host or name that tries
    /// to close the literal and run code stays inside the string and comes back unchanged.
    #[test]
    fn stored_values_cannot_escape_into_code() {
        let nasty = "x\"));alert(1);//\u{2028}</script>\\'`${1}";
        let info = ToolInfo {
            checksum: "sha256:00".into(),
            approved: vec![DetectedCapability::Net(NetCapability {
                net: vec![nasty.into()],
            })],
            signed: Some(SignedInfo {
                publisher: nasty.into(),
                name: Some(nasty.into()),
                trust: "verified".into(),
                app: nasty.into(),
                version: nasty.into(),
            }),
        };
        let script = sanctum_global_script(&info, false);
        // Exactly one JSON.parse call and one literal, which round-trips.
        assert_eq!(script.matches("JSON.parse(").count(), 1);
        let v = embedded(&script);
        assert_eq!(v["approved"][0]["net"][0], nasty);
        assert_eq!(v["signed"]["name"], nasty);
        // No raw line separator survives into the source.
        assert!(!script.contains('\u{2028}'));
        // Nothing outside the literal changed: removing it leaves the fixed template.
        let start = script.find("JSON.parse(").unwrap() + "JSON.parse(".len();
        let end = script[start..].find("));\n").unwrap() + start;
        let plain = sanctum_global_script(&ToolInfo::for_draft("00"), false);
        let ps = plain.find("JSON.parse(").unwrap() + "JSON.parse(".len();
        let pe = plain[ps..].find("));\n").unwrap() + ps;
        assert_eq!(
            format!("{}{}", &script[..start], &script[end..]),
            format!("{}{}", &plain[..ps], &plain[pe..])
        );
    }

    /// Threat-model line 1: `sanctum.tool` grants nothing. Without a card grant the script makes
    /// no request and names no Sanctum endpoint; the bridge is the only code that does.
    #[test]
    fn without_a_card_grant_the_script_reaches_nothing() {
        let script = sanctum_global_script(&ToolInfo::for_draft("00"), false);
        for never in [
            "fetch",
            "XMLHttpRequest",
            "__sanctum",
            "__TAURI",
            "postMessage",
            "smartcard",
            "WebSocket",
        ] {
            assert!(!script.contains(never), "sanctum.tool must not use {never}");
        }
        assert!(script.contains("configurable: false"));
        assert!(script.contains("writable: false"));
        assert!(script.contains("deepFreeze(JSON.parse("));
    }

    #[test]
    fn a_card_grant_adds_the_bridge_and_nothing_else() {
        let info = ToolInfo::for_draft("00");
        let with = sanctum_global_script(&info, true);
        let without = sanctum_global_script(&info, false);
        assert!(with.contains("api.smartcard = Object.freeze("));
        assert!(with.contains("const BASE = '/__sanctum/v1/';"));
        assert_eq!(with.replace(SMARTCARD_BRIDGE, ""), without);
        // One definition of window.sanctum either way: two would throw on the second.
        assert_eq!(with.matches("defineProperty(window, 'sanctum'").count(), 1);
    }

    /// Threat-model line 4: no Sanctum version reaches the page, so a networked tool cannot pick
    /// an exploit for the build it runs in. Only the three documented fields exist.
    #[test]
    fn the_app_version_is_not_exposed() {
        let v = embedded(&sanctum_global_script(&ToolInfo::for_draft("00"), false));
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["approved", "checksum", "signed"]);
        let script = sanctum_global_script(&ToolInfo::for_draft("00"), true);
        assert!(!script.contains(env!("CARGO_PKG_VERSION")));
        assert!(!script.contains("version"));
    }
}
