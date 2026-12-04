// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! The `sanctum` command line.
//!
//! `scan` and `verify` need no app data: they run the same scanner and the same bundle
//! verification as the desktop app, so a publisher's CI can fail a build that would widen
//! a tool's approval screen, and an administrator can check a file before handing it out.
//! Nothing here opens the app's database or touches the network.
//!
//! [`run`] takes the arguments and returns the text to print and an exit code, so tests
//! drive it directly. `main.rs` only prints.

use std::path::Path;

use sanctum_bundle::{
    checksum_of, parse_bundle, parse_key_id, verify, Anchor, Bundle, Trust, COMPILED_ANCHORS,
    MAX_BUNDLE_BYTES,
};
use sanctum_scan::{extract_name, scan_html, undeclared, DetectedCapability};
use serde_json::{json, Value};

/// Every check passed.
pub const EXIT_OK: u8 = 0;
/// The command ran and a check failed: undeclared capabilities, a bad signature, an
/// unanchored signer, a scan that widens a baseline.
pub const EXIT_CHECK_FAILED: u8 = 1;
/// The command could not run: bad arguments, a missing or unreadable file.
pub const EXIT_USAGE: u8 = 2;

pub const USAGE: &str = "\
sanctum scan FILE [--json] [--declared JSON|JSONFILE] [--baseline FILE]
sanctum verify FILE.sanctum [--json] [--anchor KEYID=NAME ...] [--allow-unanchored]
                            [--now UNIX]
sanctum --version

scan      List what a tool appears to use, with the scanner Sanctum runs when a tool is
          added. FILE is an .html file or a .sanctum bundle. With --declared (a JSON array
          in the scanner's shape, e.g. [\"storage\", {\"net\":[\"api.example.com\"]}]) or
          --baseline (another .html or .sanctum file), exits 1 when the scan finds anything
          not covered, which is what a CI job uses to stop a release that would ask users
          for more access.
verify    Check a .sanctum bundle the way Sanctum does before installing it: the signature,
          the file hash, who signed it, and that the scan finds nothing the publisher did
          not declare. Trusts the keys built into Sanctum unless --anchor is given.
          An unanchored signer fails unless --allow-unanchored.

Exit status: 0 all checks passed, 1 a check failed, 2 the command could not run.";

/// What a command produced: text for stdout, text for stderr, and the exit code.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: u8,
}

impl Outcome {
    fn usage(msg: impl Into<String>) -> Self {
        Outcome {
            stderr: format!("sanctum: {}\n\n{USAGE}\n", msg.into()),
            code: EXIT_USAGE,
            ..Default::default()
        }
    }
    fn error(msg: impl Into<String>) -> Self {
        Outcome {
            stderr: format!("sanctum: {}\n", msg.into()),
            code: EXIT_USAGE,
            ..Default::default()
        }
    }
}

// ── Arguments ─────────────────────────────────────────────────────────────────

const FLAGS: &[&str] = &["json", "allow-unanchored", "help"];
const VALUED: &[&str] = &["declared", "baseline", "anchor", "now"];

#[derive(Debug, Default)]
struct Args {
    pos: Vec<String>,
    flags: Vec<String>,
    opts: Vec<(String, String)>,
}

impl Args {
    fn parse(raw: &[String]) -> Result<Args, String> {
        let mut a = Args::default();
        let mut it = raw.iter();
        while let Some(s) = it.next() {
            if s == "-h" {
                a.flags.push("help".into());
            } else if let Some(name) = s.strip_prefix("--") {
                if FLAGS.contains(&name) {
                    a.flags.push(name.into());
                } else if VALUED.contains(&name) {
                    let v = it.next().ok_or_else(|| format!("--{name} needs a value"))?;
                    a.opts.push((name.into(), v.clone()));
                } else {
                    return Err(format!("unknown option --{name}"));
                }
            } else {
                a.pos.push(s.clone());
            }
        }
        Ok(a)
    }
    fn flag(&self, k: &str) -> bool {
        self.flags.iter().any(|f| f == k)
    }
    fn one(&self, k: &str) -> Result<Option<&str>, String> {
        let mut v = self
            .opts
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str());
        let first = v.next();
        if v.next().is_some() {
            return Err(format!("--{k} given more than once"));
        }
        Ok(first)
    }
    fn many(&self, k: &str) -> Vec<&str> {
        self.opts
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .collect()
    }
    /// Refuse options that belong to another command, so a typo is not silently ignored.
    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        for name in self.flags.iter().chain(self.opts.iter().map(|(n, _)| n)) {
            if name != "help" && !allowed.contains(&name.as_str()) {
                return Err(format!("--{name} does not apply to this command"));
            }
        }
        Ok(())
    }
}

/// Run one command line (without the program name).
pub fn run(raw: &[String]) -> Outcome {
    let Some(cmd) = raw.first() else {
        return Outcome::usage("give a command");
    };
    match cmd.as_str() {
        "-V" | "--version" | "version" => Outcome {
            stdout: format!("sanctum {}\n", env!("CARGO_PKG_VERSION")),
            ..Default::default()
        },
        "-h" | "--help" | "help" => Outcome {
            stdout: format!("{USAGE}\n"),
            ..Default::default()
        },
        "scan" | "verify" => {
            let args = match Args::parse(&raw[1..]) {
                Ok(a) => a,
                Err(e) => return Outcome::usage(e),
            };
            if args.flag("help") {
                return Outcome {
                    stdout: format!("{USAGE}\n"),
                    ..Default::default()
                };
            }
            let r = if cmd == "scan" {
                scan(&args)
            } else {
                verify_cmd(&args)
            };
            r.unwrap_or_else(Outcome::error)
        }
        other => Outcome::usage(format!("unknown command {other}")),
    }
}

// ── Reading files ─────────────────────────────────────────────────────────────

/// A tool read from disk: loose HTML, or the HTML inside a bundle.
struct Tool {
    html: String,
    bundle: Option<Bundle>,
}

fn read_text(path: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if !meta.is_file() {
        return Err(format!("{path}: not a file"));
    }
    if meta.len() > MAX_BUNDLE_BYTES as u64 {
        return Err(format!(
            "{path}: larger than {} MB, which Sanctum would refuse",
            MAX_BUNDLE_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("{path}: not UTF-8 text"))
}

fn is_bundle_path(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("sanctum"))
}

fn read_tool(path: &str) -> Result<Tool, String> {
    let text = read_text(path)?;
    if is_bundle_path(path) {
        let bundle = parse_bundle(&text).map_err(|e| format!("{path}: {e}"))?;
        Ok(Tool {
            html: bundle.html.clone(),
            bundle: Some(bundle),
        })
    } else {
        Ok(Tool {
            html: text,
            bundle: None,
        })
    }
}

fn parse_declared(raw: &[Value]) -> Result<Vec<DetectedCapability>, String> {
    raw.iter()
        .map(|v| {
            serde_json::from_value::<DetectedCapability>(v.clone())
                .map_err(|_| format!("not a capability Sanctum knows: {v}"))
        })
        .collect()
}

/// `--declared` takes inline JSON or a path to a JSON file.
fn read_declared(spec: &str) -> Result<Vec<DetectedCapability>, String> {
    let text = if spec.trim_start().starts_with('[') {
        spec.to_string()
    } else {
        read_text(spec)?
    };
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("--declared is not JSON: {e}"))?;
    let arr = v
        .as_array()
        .ok_or("--declared must be a JSON array of capabilities")?;
    parse_declared(arr)
}

fn summary(caps: &[DetectedCapability]) -> Vec<String> {
    caps.iter().map(|c| c.to_plain_language()).collect()
}

fn lines(caps: &[DetectedCapability]) -> String {
    if caps.is_empty() {
        return "  nothing beyond showing HTML\n".into();
    }
    summary(caps).iter().map(|s| format!("  {s}\n")).collect()
}

// ── scan ──────────────────────────────────────────────────────────────────────

fn scan(a: &Args) -> Result<Outcome, String> {
    a.only(&["json", "declared", "baseline"])?;
    let [path] = a.pos.as_slice() else {
        return Ok(Outcome::usage("scan takes one file"));
    };
    let declared = a.one("declared")?;
    let baseline = a.one("baseline")?;
    if declared.is_some() && baseline.is_some() {
        return Ok(Outcome::usage("give --declared or --baseline, not both"));
    }

    let tool = read_tool(path)?;
    let detected = scan_html(&tool.html);
    let allowed = match (declared, baseline) {
        (Some(d), _) => Some(read_declared(d)?),
        (_, Some(b)) => Some(scan_html(&read_tool(b)?.html)),
        _ => None,
    };
    let extra = allowed.as_ref().map(|al| undeclared(&detected, al));
    let failed = extra.as_ref().is_some_and(|e| !e.is_empty());
    let code = if failed { EXIT_CHECK_FAILED } else { EXIT_OK };

    let stdout = if a.flag("json") {
        let mut out = json!({
            "file": path,
            "checksum": checksum_of(&tool.html),
            "name": extract_name(&tool.html),
            "bundle": tool.bundle.is_some(),
            "capabilities": detected,
            "summary": summary(&detected),
        });
        if let Some(e) = &extra {
            out["undeclared"] = json!(e);
            out["ok"] = json!(!failed);
        }
        format!("{}\n", serde_json::to_string_pretty(&out).expect("json"))
    } else {
        let mut s = format!(
            "{}\n{}\n\nAsks for:\n{}",
            extract_name(&tool.html),
            checksum_of(&tool.html),
            lines(&detected)
        );
        match &extra {
            Some(e) if e.is_empty() => s.push_str("\nEverything it uses is covered.\n"),
            Some(e) => {
                let what = if baseline.is_some() {
                    "the baseline"
                } else {
                    "the declaration"
                };
                s.push_str(&format!("\nNot covered by {what}:\n"));
                for x in e {
                    s.push_str(&format!("  {x}\n"));
                }
            }
            None => {}
        }
        s
    };
    Ok(Outcome {
        stdout,
        code,
        ..Default::default()
    })
}

// ── verify ────────────────────────────────────────────────────────────────────

fn anchors(specs: &[&str]) -> Result<Vec<Anchor>, String> {
    if specs.is_empty() {
        return COMPILED_ANCHORS
            .iter()
            .map(|(id, name)| {
                Ok(Anchor {
                    key: parse_key_id(id)?,
                    name: (*name).to_string(),
                })
            })
            .collect();
    }
    specs
        .iter()
        .map(|spec| {
            let (id, name) = spec
                .split_once('=')
                .ok_or("--anchor is KEYID=NAME, e.g. ed25519:AbC...=Example Ltd")?;
            if name.trim().is_empty() {
                return Err("--anchor needs a name after =".to_string());
            }
            Ok(Anchor {
                key: parse_key_id(id).map_err(|e| format!("--anchor {id}: {e}"))?,
                name: name.to_string(),
            })
        })
        .collect()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn verify_cmd(a: &Args) -> Result<Outcome, String> {
    a.only(&["json", "anchor", "allow-unanchored", "now"])?;
    let [path] = a.pos.as_slice() else {
        return Ok(Outcome::usage("verify takes one .sanctum file"));
    };
    if !is_bundle_path(path) {
        return Ok(Outcome::usage(
            "verify takes a .sanctum bundle; use scan for a loose .html file",
        ));
    }
    let anchors = anchors(&a.many("anchor"))?;
    let now = match a.one("now")? {
        Some(v) => v
            .parse()
            .map_err(|_| "--now must be a Unix time in seconds")?,
        None => now_unix(),
    };
    let json_out = a.flag("json");
    let allow_unanchored = a.flag("allow-unanchored");

    // A file that is not a bundle at all cannot be checked: that is a usage error. A bundle
    // that parses but fails verification is a failed check.
    let tool = read_tool(path)?;
    let bundle = tool.bundle.expect("read_tool parses .sanctum files");

    let v = match verify(&bundle, &anchors, now) {
        Ok(v) => v,
        Err(e) => {
            let stdout = if json_out {
                let out = json!({ "file": path, "ok": false, "error": e.to_string() });
                format!("{}\n", serde_json::to_string_pretty(&out).expect("json"))
            } else {
                format!("NOT VALID: {e}\n")
            };
            return Ok(Outcome {
                stdout,
                code: EXIT_CHECK_FAILED,
                ..Default::default()
            });
        }
    };
    let st = &v.statement;
    let detected = scan_html(&bundle.html);
    let (declared, declared_err) = match parse_declared(&st.declared) {
        Ok(d) => (d, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let missing = if declared_err.is_some() {
        Vec::new()
    } else {
        undeclared(&detected, &declared)
    };
    let (anchored, publisher, reason) = match &v.trust {
        Trust::Anchored { publisher } => (true, Some(publisher.clone()), None),
        Trust::Unanchored { reason } => (false, None, reason.clone()),
    };

    let mut problems = Vec::new();
    if let Some(e) = &declared_err {
        problems.push(format!("the declaration cannot be read: {e}"));
    }
    if !missing.is_empty() {
        problems.push(format!(
            "the file uses capabilities the publisher did not declare: {}",
            missing.join("; ")
        ));
    }
    if !anchored && !allow_unanchored {
        problems.push(
            "the signer is not a trusted publisher (use --allow-unanchored to accept it)".into(),
        );
    }
    let ok = problems.is_empty();

    let stdout = if json_out {
        let out = json!({
            "file": path,
            "ok": ok,
            "app_id": st.app_id,
            "name": st.name,
            "version": st.version,
            "checksum": st.checksum,
            "issued_at": st.issued_at,
            "signer": v.signer_key,
            "trust": {
                "anchored": anchored,
                "publisher": publisher,
                "reason": reason,
            },
            "declared": st.declared,
            "capabilities": detected,
            "summary": summary(&detected),
            "undeclared": missing,
            "problems": problems,
        });
        format!("{}\n", serde_json::to_string_pretty(&out).expect("json"))
    } else {
        let trust = match (&publisher, &reason) {
            (Some(p), _) => format!("{p} (trusted publisher)"),
            (None, Some(r)) => format!("not a trusted publisher ({r})"),
            (None, None) => "not a trusted publisher".into(),
        };
        let mut s = format!(
            "{} {}\napp id     {}\nfile hash  {} (matches the signature)\nsigned by  {}\nsigner key {}\n\nAsks for:\n{}",
            st.name,
            st.version,
            st.app_id,
            st.checksum,
            trust,
            v.signer_key,
            lines(&detected),
        );
        if ok {
            s.push_str("\nOK: Sanctum would accept this bundle.\n");
        } else {
            s.push_str("\nNOT OK:\n");
            for p in &problems {
                s.push_str(&format!("  {p}\n"));
            }
        }
        s
    };
    Ok(Outcome {
        stdout,
        code: if ok { EXIT_OK } else { EXIT_CHECK_FAILED },
        ..Default::default()
    })
}
