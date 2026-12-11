// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! A tool's saved data, moved in and out from the library.
//!
//! A tool keeps its data in the WebView's own storage for its origin,
//! `sanctum-tool://tool-{id}`. Sanctum has no storage API of its own and no database rows per
//! tool: the bytes live wherever WKWebView, WebView2 or WebKitGTK keep site data, in a format
//! each engine owns. Reading those files from Rust would mean three private, version-specific
//! formats, so Sanctum does not.
//!
//! Instead it asks the WebView. To export, import or erase, Sanctum opens a hidden window on
//! the tool's own origin that loads a short page Sanctum wrote, never the tool's code. The page
//! reads or writes `localStorage` and talks back to Rust through `__sanctum/v1/data/…` on the
//! same origin, the way the smart card bridge does: plain GET requests, so it works where a
//! custom-scheme request body does not arrive. The tool's window must be closed, and Sanctum
//! refuses to open it while a job runs, so the tool's code never shares the origin with the page.
//!
//! What the file holds is `localStorage` only. IndexedDB values are structured clones (blobs,
//! dates, typed arrays, keys of several types) and cannot be written to JSON without loss, so
//! they are not exported; Sanctum counts the IndexedDB databases and says so. Erasing does
//! cover IndexedDB and the Cache API, because deleting needs no serialisation.
//!
//! Every file Sanctum reads is untrusted: [`parse_file`] checks size, shape and every field,
//! and [`check_target`] refuses data meant for a different app. Importing writes only to the
//! tool's storage. It never touches the database, so it cannot change approvals or anything
//! else the tool is allowed to do.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use base64::Engine;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

/// The value of `format` in every file this version writes and the only one it reads.
pub const FORMAT: &str = "sanctum-tool-data/1";
/// Largest file Sanctum will read as tool data. WebViews give an origin about 5 MB of
/// `localStorage`; JSON escaping can roughly double that.
pub const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
/// Largest total of keys and values, in UTF-8 bytes, in one file or one export.
pub const MAX_DATA_BYTES: usize = 12 * 1024 * 1024;
/// Most entries one file may hold.
pub const MAX_ENTRIES: usize = 100_000;
/// Bytes per request between the page and Rust, before base64.
pub const CHUNK_BYTES: usize = 24 * 1024;
/// Longest tool name a file may carry.
const MAX_NAME_CHARS: usize = 200;
/// How long a job may take before Sanctum gives up and closes the hidden window.
pub const JOB_TIMEOUT_SECS: u64 = 30;
/// The bridge operations, under [`crate::BRIDGE_PREFIX`].
pub const OP_PREFIX: &str = "data/";

/// Keeping data on delete, export and import run on macOS and Linux only. On Windows, wry
/// serves a tool from `http://sanctum-tool.tool-{id}/`, and whether each tool there really has
/// an origin of its own is not yet confirmed (F5 in docs/security-review-threat-model.md). Data
/// kept across a delete and handed back to an id would make a shared origin matter more, so on
/// Windows Delete works as before (the data is left behind and nothing can reach it again) and
/// the export and import commands refuse.
pub const SUPPORTED: bool = cfg!(not(windows));
/// What the export and import commands answer on Windows.
pub const UNSUPPORTED: &str = "Exporting and importing tool data is not available on Windows yet.";

// ── File format ───────────────────────────────────────────────────────────────

/// One `localStorage` item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub key: String,
    pub value: String,
}

/// A file of tool data, as written to disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolDataFile {
    pub format: String,
    /// The publisher's app id for a signed tool; `None` for a tool added from a file.
    pub app_id: Option<String>,
    /// The tool's name in the library when it was exported. For display only.
    pub name: String,
    /// SHA-256 of the version that was current when it was exported, lowercase hex.
    pub checksum: String,
    /// RFC 3339.
    pub exported_at: String,
    /// The tool's `localStorage`.
    pub entries: Vec<Entry>,
}

/// The tool a file is being imported into.
#[derive(Debug, Clone)]
pub struct Target {
    pub app_id: Option<String>,
    pub name: String,
    pub checksum: Option<String>,
}

/// How a file relates to the tool it is being imported into, once [`check_target`] allows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// True when both are signed and carry the same app id.
    pub same_app: bool,
    /// True when the file came from the version the tool runs now.
    pub same_version: bool,
}

/// Build the file for an export.
pub fn build_file(
    name: &str,
    app_id: Option<&str>,
    checksum: &str,
    entries: Vec<Entry>,
    now: chrono::DateTime<chrono::Utc>,
) -> ToolDataFile {
    ToolDataFile {
        format: FORMAT.into(),
        app_id: app_id.map(str::to_string),
        name: name.chars().take(MAX_NAME_CHARS).collect(),
        checksum: checksum.to_string(),
        exported_at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        entries,
    }
}

pub fn to_bytes(file: &ToolDataFile) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(file).map_err(|e| format!("Could not write the file: {e}"))
}

/// Same rule as a bundle's app id (crates/sanctum-bundle).
fn valid_app_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-' || b == b'_'
        })
        && !id.starts_with('.')
        && !id.ends_with('.')
        && !id.contains("..")
}

fn valid_checksum(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Check a list of entries: count, total size, no key twice.
pub fn check_entries(entries: &[Entry]) -> Result<(), String> {
    if entries.len() > MAX_ENTRIES {
        return Err(format!(
            "The file holds {} items. Sanctum imports at most {MAX_ENTRIES}.",
            entries.len()
        ));
    }
    let mut total = 0usize;
    let mut seen = HashSet::with_capacity(entries.len());
    for e in entries {
        total = total
            .saturating_add(e.key.len())
            .saturating_add(e.value.len());
        if total > MAX_DATA_BYTES {
            return Err("The data in the file is too large.".into());
        }
        if !seen.insert(e.key.as_str()) {
            return Err("The file lists the same key twice.".into());
        }
    }
    Ok(())
}

/// Read a file of tool data. Everything in it is checked; nothing in it is trusted.
pub fn parse_file(bytes: &[u8]) -> Result<ToolDataFile, String> {
    const NOT_OURS: &str = "This is not a Sanctum tool data file.";
    if bytes.len() > MAX_FILE_BYTES {
        return Err("This file is too large to be Sanctum tool data.".into());
    }
    // The format is checked first, on its own, so a file from a later version gets a clear
    // answer instead of a complaint about fields this version does not know.
    #[derive(Deserialize)]
    struct Head {
        format: Option<serde_json::Value>,
    }
    let head: Head = serde_json::from_slice(bytes).map_err(|_| NOT_OURS.to_string())?;
    match head.format {
        Some(serde_json::Value::String(f)) if f == FORMAT => {}
        Some(serde_json::Value::String(f)) if f.starts_with("sanctum-tool-data/") => return Err(
            "This file was written by a newer version of Sanctum. Update Sanctum, then try again."
                .into(),
        ),
        _ => return Err(NOT_OURS.into()),
    }
    let file: ToolDataFile =
        serde_json::from_slice(bytes).map_err(|e| format!("{NOT_OURS} ({e})"))?;

    let name_ok = !file.name.trim().is_empty()
        && file.name.chars().count() <= MAX_NAME_CHARS
        && !file.name.chars().any(char::is_control);
    if !name_ok {
        return Err("The tool name in the file is not valid.".into());
    }
    if let Some(id) = &file.app_id {
        if !valid_app_id(id) {
            return Err("The app id in the file is not valid.".into());
        }
    }
    if !valid_checksum(&file.checksum) {
        return Err("The checksum in the file is not valid.".into());
    }
    if chrono::DateTime::parse_from_rfc3339(&file.exported_at).is_err() {
        return Err("The export date in the file is not valid.".into());
    }
    check_entries(&file.entries)?;
    Ok(file)
}

/// May `file` go into `target`? Data from a signed app goes only into the same app. Data from
/// a tool added from a file goes only into another such tool, and only after the user confirms,
/// because nothing proves the two are the same tool.
pub fn check_target(file: &ToolDataFile, target: &Target) -> Result<Match, String> {
    let same_version = target.checksum.as_deref() == Some(file.checksum.as_str());
    match (&target.app_id, &file.app_id) {
        (Some(want), Some(got)) if want == got => Ok(Match {
            same_app: true,
            same_version,
        }),
        (Some(want), Some(got)) => Err(format!(
            "This file holds data for the app {got}. {} is the app {want}, so Sanctum will not import it.",
            target.name
        )),
        (Some(_), None) => Err(format!(
            "This file holds data from a tool without a publisher signature. {} is a signed app, so Sanctum will not import it.",
            target.name
        )),
        (None, Some(got)) => Err(format!(
            "This file holds data for the signed app {got}. Import it into that app."
        )),
        (None, None) => Ok(Match {
            same_app: false,
            same_version,
        }),
    }
}

// ── Jobs between Rust and the hidden page ─────────────────────────────────────

/// What a hidden window is opened to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Read `localStorage`.
    Export,
    /// Replace `localStorage` with these entries.
    Import(Vec<Entry>),
    /// Erase `localStorage`, IndexedDB and the Cache API.
    Clear,
}

impl Job {
    fn name(&self) -> &'static str {
        match self {
            Job::Export => "export",
            Job::Import(_) => "import",
            Job::Clear => "clear",
        }
    }
}

/// What a finished job reports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// The entries read, for an export.
    pub entries: Vec<Entry>,
    /// Items read, written or erased.
    pub count: u64,
    /// IndexedDB databases the origin has (after the job), when the WebView can say.
    pub indexed_db: Option<u32>,
}

type Reply = Result<Outcome, String>;

struct Session {
    nonce: String,
    job: Job,
    /// For an import: the entries as JSON, handed to the page in chunks.
    outgoing: Vec<u8>,
    /// For an export: what the page has sent so far.
    received: Vec<u8>,
    next_chunk: usize,
    reply: Option<oneshot::Sender<Reply>>,
}

/// Jobs in progress, by tool id. At most one per tool.
#[derive(Default)]
pub struct ToolDataState(Mutex<HashMap<String, Session>>);

/// A bridge answer: status and JSON body.
pub type BridgeAnswer = (u16, serde_json::Value);

fn refuse(status: u16, msg: &str) -> BridgeAnswer {
    (status, serde_json::json!({ "error": msg }))
}

fn http_response(
    status: u16,
    content_type: &str,
    csp: Option<&str>,
    body: Vec<u8>,
) -> tauri::http::Response<Vec<u8>> {
    let mut b = tauri::http::Response::builder()
        .status(status)
        .header("Content-Type", content_type)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("X-Frame-Options", "DENY");
    if let Some(csp) = csp {
        b = b.header("Content-Security-Policy", csp);
    }
    b.body(body).expect("valid response")
}

fn json_answer((status, body): BridgeAnswer) -> tauri::http::Response<Vec<u8>> {
    http_response(
        status,
        "application/json; charset=utf-8",
        Some("default-src 'none'"),
        body.to_string().into_bytes(),
    )
}

fn query_param(uri: &str, key: &str) -> Option<String> {
    let parsed = url::Url::parse(uri).ok()?;
    parsed
        .query_pairs()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.into_owned())
}

/// Compare without stopping at the first difference.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

impl ToolDataState {
    /// Start a job for `tool_id`. Returns the page's nonce and where the result will arrive.
    pub fn begin(
        &self,
        tool_id: &str,
        job: Job,
    ) -> Result<(String, oneshot::Receiver<Reply>), String> {
        let mut map = self.0.lock().unwrap();
        if map.contains_key(tool_id) {
            return Err("Sanctum is already working on this tool's data.".into());
        }
        let outgoing = match &job {
            Job::Import(entries) => serde_json::to_vec(entries).map_err(|e| e.to_string())?,
            _ => Vec::new(),
        };
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let (tx, rx) = oneshot::channel();
        map.insert(
            tool_id.to_string(),
            Session {
                nonce: nonce.clone(),
                job,
                outgoing,
                received: Vec::new(),
                next_chunk: 0,
                reply: Some(tx),
            },
        );
        Ok((nonce, rx))
    }

    /// Forget the job for `tool_id`, finished or not.
    pub fn end(&self, tool_id: &str) {
        self.0.lock().unwrap().remove(tool_id);
    }

    /// True while a job for `tool_id` runs. Its tool window must not open meanwhile.
    pub fn is_active(&self, tool_id: &str) -> bool {
        self.0.lock().unwrap().contains_key(tool_id)
    }

    /// The page for the job running on `tool_id`, if the request carries its nonce.
    pub fn page(&self, tool_id: &str, uri: &str) -> Option<(String, String)> {
        let map = self.0.lock().unwrap();
        let s = map.get(tool_id)?;
        let n = query_param(uri, "n")?;
        same_secret(&n, &s.nonce).then(|| (page_html(&s.nonce, s.job.name()), page_csp(&s.nonce)))
    }

    /// Answer a request from the window labelled `tool-{tool_id}` while a job runs for it.
    /// `None` when no job runs, so the request goes to the tool's own files as usual. While a
    /// job runs, the window gets Sanctum's page and the data operations, and nothing else: not
    /// the tool's files, not the smart card bridge.
    pub fn respond(
        &self,
        tool_id: &str,
        relative: &str,
        uri: &str,
    ) -> Option<tauri::http::Response<Vec<u8>>> {
        if !self.is_active(tool_id) {
            return None;
        }
        let path = relative.trim_start_matches('/');
        let op = path
            .strip_prefix(crate::BRIDGE_PREFIX)
            .and_then(|p| p.strip_prefix(OP_PREFIX));
        Some(match op {
            Some("page") => match self.page(tool_id, uri) {
                Some((html, csp)) => http_response(
                    200,
                    "text/html; charset=utf-8",
                    Some(&csp),
                    html.into_bytes(),
                ),
                None => json_answer(refuse(403, "wrong nonce")),
            },
            Some(op @ ("put" | "get" | "done")) => json_answer(self.handle(tool_id, op, uri)),
            _ => json_answer(refuse(
                404,
                "not available while Sanctum works on this tool's data",
            )),
        })
    }

    /// Answer one `__sanctum/v1/data/{op}` request. `tool_id` comes from the window label.
    pub fn handle(&self, tool_id: &str, op: &str, uri: &str) -> BridgeAnswer {
        let mut map = self.0.lock().unwrap();
        let Some(s) = map.get_mut(tool_id) else {
            return refuse(404, "no job");
        };
        match query_param(uri, "n") {
            Some(n) if same_secret(&n, &s.nonce) => {}
            _ => return refuse(403, "wrong nonce"),
        }
        if s.reply.is_none() {
            return refuse(409, "job finished");
        }
        let index = || -> Option<usize> { query_param(uri, "i")?.parse().ok() };

        match op {
            "put" => {
                if s.job != Job::Export {
                    return refuse(409, "not an export");
                }
                if index() != Some(s.next_chunk) {
                    return refuse(400, "chunk out of order");
                }
                let Some(chunk) = query_param(uri, "d").and_then(|d| {
                    base64::engine::general_purpose::STANDARD
                        .decode(d.as_bytes())
                        .ok()
                }) else {
                    return refuse(400, "bad chunk");
                };
                if chunk.len() > CHUNK_BYTES {
                    return refuse(400, "chunk too large");
                }
                if s.received.len() + chunk.len() > MAX_DATA_BYTES {
                    let reply = s.reply.take();
                    if let Some(tx) = reply {
                        let _ = tx.send(Err(
                            "The tool has saved more data than Sanctum can export (12 MB).".into(),
                        ));
                    }
                    return refuse(413, "too large");
                }
                s.received.extend_from_slice(&chunk);
                s.next_chunk += 1;
                (200, serde_json::json!({ "ok": true }))
            }
            "get" => {
                if !matches!(s.job, Job::Import(_)) {
                    return refuse(409, "not an import");
                }
                let Some(i) = index() else {
                    return refuse(400, "bad index");
                };
                let start = i.saturating_mul(CHUNK_BYTES);
                if start > s.outgoing.len() || (start == s.outgoing.len() && i != 0) {
                    return refuse(400, "no such chunk");
                }
                let end = (start + CHUNK_BYTES).min(s.outgoing.len());
                let d = base64::engine::general_purpose::STANDARD.encode(&s.outgoing[start..end]);
                (
                    200,
                    serde_json::json!({ "d": d, "last": end == s.outgoing.len() }),
                )
            }
            "done" => {
                let reply = finish(s, uri);
                if let Some(tx) = s.reply.take() {
                    let _ = tx.send(reply);
                }
                (200, serde_json::json!({ "ok": true }))
            }
            _ => refuse(404, "unknown operation"),
        }
    }
}

/// Turn the page's `done` report into the job's result.
fn finish(s: &Session, uri: &str) -> Reply {
    if query_param(uri, "ok").as_deref() != Some("1") {
        let why: String = query_param(uri, "error")
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control())
            .take(300)
            .collect();
        return Err(if why.is_empty() {
            "The tool's storage could not be reached.".into()
        } else {
            format!("The tool's storage could not be reached: {why}")
        });
    }
    let count = query_param(uri, "count")
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let indexed_db = query_param(uri, "idb").and_then(|c| c.parse::<u32>().ok());
    let entries = match s.job {
        Job::Export => {
            let entries: Vec<Entry> = serde_json::from_slice(&s.received)
                .map_err(|_| "The tool's storage came back in a form Sanctum cannot read.")?;
            check_entries(&entries)?;
            entries
        }
        _ => Vec::new(),
    };
    Ok(Outcome {
        count: if s.job == Job::Export {
            entries.len() as u64
        } else {
            count
        },
        entries,
        indexed_db,
    })
}

// ── The page ──────────────────────────────────────────────────────────────────

/// Policy for the page: its one script, and requests to its own origin only.
pub fn page_csp(nonce: &str) -> String {
    format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; connect-src 'self' sanctum-tool:; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    )
}

/// The page the hidden window loads. `nonce` is hex and `job` one of three fixed words, so
/// neither can break out of the script.
pub fn page_html(nonce: &str, job: &str) -> String {
    debug_assert!(nonce.bytes().all(|b| b.is_ascii_hexdigit()));
    debug_assert!(["export", "import", "clear"].contains(&job));
    PAGE.replace("{NONCE}", nonce)
        .replace("{JOB}", job)
        .replace("{CHUNK}", &CHUNK_BYTES.to_string())
}

const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<title>Sanctum</title>
<script nonce="{NONCE}">
(async function () {
  'use strict';
  const N = '{NONCE}', JOB = '{JOB}', CHUNK = {CHUNK}, BASE = '/__sanctum/v1/data/';
  async function call(op, params) {
    const qs = new URLSearchParams(Object.assign({ n: N }, params));
    const r = await fetch(BASE + op + '?' + qs.toString(), { cache: 'no-store' });
    const j = await r.json();
    if (!r.ok || j.error) throw new Error(j.error || ('status ' + r.status));
    return j;
  }
  function b64(bytes) {
    let s = '';
    for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode.apply(null, bytes.subarray(i, i + 0x8000));
    return btoa(s);
  }
  function unb64(s) {
    const bin = atob(s), out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }
  function readAll() {
    const out = [];
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i);
      if (k !== null) out.push({ key: k, value: localStorage.getItem(k) ?? '' });
    }
    return out;
  }
  async function idbCount() {
    try { if (self.indexedDB && indexedDB.databases) return (await indexedDB.databases()).length; } catch (e) {}
    return -1;
  }
  function dropDb(name) {
    return new Promise(function (resolve, reject) {
      const r = indexedDB.deleteDatabase(name);
      r.onsuccess = function () { resolve(); };
      r.onerror = function () { reject(r.error); };
    });
  }
  try {
    let count = 0;
    if (JOB === 'export') {
      const bytes = new TextEncoder().encode(JSON.stringify(readAll()));
      let i = 0;
      do {
        await call('put', { i: String(i), d: b64(bytes.subarray(i * CHUNK, (i + 1) * CHUNK)) });
        i++;
      } while (i * CHUNK < bytes.length);
    } else if (JOB === 'import') {
      const parts = [];
      for (let i = 0; ; i++) {
        const j = await call('get', { i: String(i) });
        parts.push(unb64(j.d));
        if (j.last) break;
      }
      let size = 0; for (const p of parts) size += p.length;
      const all = new Uint8Array(size); let at = 0;
      for (const p of parts) { all.set(p, at); at += p.length; }
      const entries = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(all));
      const before = readAll();
      try {
        localStorage.clear();
        for (const e of entries) localStorage.setItem(e.key, e.value);
      } catch (e) {
        // Put back what was there, so a full quota does not leave half of each.
        localStorage.clear();
        for (const b of before) { try { localStorage.setItem(b.key, b.value); } catch (_) {} }
        throw e;
      }
      count = entries.length;
    } else if (JOB === 'clear') {
      count = localStorage.length;
      localStorage.clear();
      if (self.indexedDB && indexedDB.databases) {
        for (const d of await indexedDB.databases()) if (d.name) await dropDb(d.name);
      }
      if (self.caches) { for (const k of await caches.keys()) await caches.delete(k); }
    }
    await call('done', { ok: '1', count: String(count), idb: String(await idbCount()) });
  } catch (e) {
    try { await call('done', { ok: '0', error: String((e && e.message) || e).slice(0, 300) }); } catch (_) {}
  }
})();
</script>
"#;

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const SUM: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

    fn entry(k: &str, v: &str) -> Entry {
        Entry {
            key: k.into(),
            value: v.into(),
        }
    }

    fn sample(app_id: Option<&str>) -> ToolDataFile {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-26T10:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc);
        build_file(
            "OTP Vault",
            app_id,
            SUM,
            vec![
                entry("otp:vault", "{\"ct\":\"abc\"}"),
                entry("é", "ü\u{1F600}"),
            ],
            now,
        )
    }

    fn target(app_id: Option<&str>) -> Target {
        Target {
            app_id: app_id.map(str::to_string),
            name: "OTP Vault".into(),
            checksum: Some(SUM.into()),
        }
    }

    fn json(v: serde_json::Value) -> Vec<u8> {
        serde_json::to_vec(&v).unwrap()
    }

    // ── Format ────────────────────────────────────────────────────────────────

    #[test]
    fn a_file_reads_back_as_it_was_written() {
        let file = sample(Some("sh.enigma.otp-vault"));
        let bytes = to_bytes(&file).unwrap();
        assert_eq!(parse_file(&bytes).unwrap(), file);
        assert_eq!(file.format, "sanctum-tool-data/1");
        assert_eq!(file.exported_at, "2026-11-26T10:00:00Z");
        // And an unsigned one.
        let file = sample(None);
        assert_eq!(parse_file(&to_bytes(&file).unwrap()).unwrap(), file);
    }

    #[test]
    fn data_goes_only_into_the_same_app() {
        let signed = sample(Some("sh.enigma.otp-vault"));
        let m = check_target(&signed, &target(Some("sh.enigma.otp-vault"))).unwrap();
        assert!(m.same_app && m.same_version);

        let other = check_target(&signed, &target(Some("sh.enigma.notes"))).unwrap_err();
        assert!(other.contains("sh.enigma.otp-vault") && other.contains("sh.enigma.notes"));
        // Signed data does not go into a tool added from a file, nor the reverse.
        assert!(check_target(&signed, &target(None)).is_err());
        assert!(check_target(&sample(None), &target(Some("sh.enigma.otp-vault"))).is_err());

        // Unsigned into unsigned is allowed, but not called the same app.
        let mut t = target(None);
        t.checksum = Some("f".repeat(64));
        let m = check_target(&sample(None), &t).unwrap();
        assert!(!m.same_app && !m.same_version);
    }

    #[test]
    fn oversize_files_are_refused_before_parsing() {
        let big = vec![b' '; MAX_FILE_BYTES + 1];
        assert!(parse_file(&big).unwrap_err().contains("too large"));
    }

    #[test]
    fn too_much_data_or_too_many_entries_is_refused() {
        let mut file = sample(None);
        file.entries = vec![entry("k", &"x".repeat(MAX_DATA_BYTES))];
        assert!(parse_file(&to_bytes(&file).unwrap())
            .unwrap_err()
            .contains("too large"));

        let many: Vec<Entry> = (0..=MAX_ENTRIES)
            .map(|i| entry(&i.to_string(), ""))
            .collect();
        assert!(check_entries(&many).unwrap_err().contains("at most"));
    }

    #[test]
    fn malformed_files_are_refused() {
        let good = serde_json::to_value(sample(Some("sh.enigma.otp-vault"))).unwrap();
        let with = |field: &str, v: serde_json::Value| {
            let mut x = good.clone();
            x[field] = v;
            json(x)
        };
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("not json", b"{not json".to_vec()),
            ("array", b"[]".to_vec()),
            ("no format", {
                let mut x = good.clone();
                x.as_object_mut().unwrap().remove("format");
                json(x)
            }),
            ("other format", with("format", "something-else/1".into())),
            ("bad app id", with("app_id", "../etc".into())),
            ("upper app id", with("app_id", "Sh.Enigma".into())),
            ("bad checksum", with("checksum", "sha256:abc".into())),
            ("empty name", with("name", " ".into())),
            ("control in name", with("name", "a\u{7}b".into())),
            ("bad date", with("exported_at", "yesterday".into())),
            ("entries not a list", with("entries", "x".into())),
            (
                "entry missing value",
                with("entries", serde_json::json!([{ "key": "k" }])),
            ),
            (
                "entry value not a string",
                with("entries", serde_json::json!([{ "key": "k", "value": 1 }])),
            ),
            (
                "duplicate key",
                with(
                    "entries",
                    serde_json::json!([{ "key": "k", "value": "1" }, { "key": "k", "value": "2" }]),
                ),
            ),
            (
                "unknown field",
                with("approvals", serde_json::json!(["storage"])),
            ),
        ];
        for (what, bytes) in cases {
            assert!(parse_file(&bytes).is_err(), "{what} was accepted");
        }
    }

    #[test]
    fn a_file_cannot_carry_approvals_or_capabilities() {
        // The format has no place for them, so a file that tries is not a valid file.
        let mut x = serde_json::to_value(sample(None)).unwrap();
        x["capabilities"] = serde_json::json!([{ "net": ["evil.example"] }]);
        assert!(parse_file(&json(x)).is_err());
        let mut x = serde_json::to_value(sample(None)).unwrap();
        x["entries"] = serde_json::json!([{ "key": "k", "value": "v", "approve": true }]);
        assert!(parse_file(&json(x)).is_err());
    }

    #[test]
    fn a_newer_format_gets_its_own_message() {
        let mut x = serde_json::to_value(sample(None)).unwrap();
        x["format"] = "sanctum-tool-data/2".into();
        assert!(parse_file(&json(x)).unwrap_err().contains("newer version"));
    }

    // ── Bridge ────────────────────────────────────────────────────────────────

    fn uri(op: &str, q: &str) -> String {
        format!("sanctum-tool://tool-t/__sanctum/v1/data/{op}?{q}")
    }

    fn enc(s: &str) -> String {
        url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
    }

    #[tokio::test]
    async fn an_export_arrives_in_order_and_is_checked() {
        let st = ToolDataState::default();
        let (n, rx) = st.begin("t", Job::Export).unwrap();
        assert!(st.is_active("t"));
        assert!(st.begin("t", Job::Clear).is_err(), "one job per tool");

        let payload = serde_json::to_vec(&vec![entry("a", "1"), entry("b", "ü")]).unwrap();
        let (one, two) = payload.split_at(5);
        // Out of order is refused.
        let (code, _) = st.handle(
            "t",
            "put",
            &uri("put", &format!("n={n}&i=1&d={}", enc(&B64.encode(two)))),
        );
        assert_eq!(code, 400);
        for (i, part) in [one, two].iter().enumerate() {
            let (code, _) = st.handle(
                "t",
                "put",
                &uri("put", &format!("n={n}&i={i}&d={}", enc(&B64.encode(part)))),
            );
            assert_eq!(code, 200);
        }
        st.handle(
            "t",
            "done",
            &uri("done", &format!("n={n}&ok=1&count=99&idb=2")),
        );
        let out = rx.await.unwrap().unwrap();
        assert_eq!(out.entries, vec![entry("a", "1"), entry("b", "ü")]);
        assert_eq!(
            out.count, 2,
            "the count is what arrived, not what the page claims"
        );
        assert_eq!(out.indexed_db, Some(2));
        // Finished means finished.
        let (code, _) = st.handle("t", "done", &uri("done", &format!("n={n}&ok=1")));
        assert_eq!(code, 409);
        st.end("t");
        assert!(!st.is_active("t"));
    }

    #[tokio::test]
    async fn requests_need_the_job_and_its_nonce() {
        let st = ToolDataState::default();
        assert_eq!(st.handle("t", "get", &uri("get", "n=x&i=0")).0, 404);
        let (n, _rx) = st.begin("t", Job::Import(vec![entry("a", "1")])).unwrap();
        assert_eq!(st.handle("t", "get", &uri("get", "n=wrong&i=0")).0, 403);
        assert_eq!(st.handle("t", "get", &uri("get", "i=0")).0, 403);
        // Another tool's window has no job, even with the right nonce.
        assert_eq!(
            st.handle("u", "get", &uri("get", &format!("n={n}&i=0"))).0,
            404
        );
        // The page is served only with the nonce.
        assert!(st.page("t", &uri("page", "n=wrong")).is_none());
        let (html, csp) = st.page("t", &uri("page", &format!("n={n}"))).unwrap();
        assert!(html.contains(&format!("nonce=\"{n}\"")) && html.contains("JOB = 'import'"));
        assert!(csp.contains(&format!("'nonce-{n}'")) && csp.starts_with("default-src 'none'"));
        // An import job takes no uploads.
        assert_eq!(
            st.handle("t", "put", &uri("put", &format!("n={n}&i=0&d=AA==")))
                .0,
            409
        );
    }

    #[tokio::test]
    async fn an_import_is_handed_out_in_chunks() {
        let st = ToolDataState::default();
        let big = "x".repeat(CHUNK_BYTES + 10);
        let entries = vec![entry("k", &big)];
        let (n, _rx) = st.begin("t", Job::Import(entries.clone())).unwrap();
        let mut got = Vec::new();
        for i in 0.. {
            let (code, body) = st.handle("t", "get", &uri("get", &format!("n={n}&i={i}")));
            assert_eq!(code, 200);
            got.extend(B64.decode(body["d"].as_str().unwrap()).unwrap());
            if body["last"].as_bool().unwrap() {
                assert_eq!(i, 1);
                break;
            }
        }
        assert_eq!(serde_json::from_slice::<Vec<Entry>>(&got).unwrap(), entries);
        assert_eq!(
            st.handle("t", "get", &uri("get", &format!("n={n}&i=5"))).0,
            400
        );
    }

    #[tokio::test]
    async fn an_export_too_large_fails_the_job() {
        let st = ToolDataState::default();
        let (n, rx) = st.begin("t", Job::Export).unwrap();
        let chunk = enc(&B64.encode(vec![b'x'; CHUNK_BYTES]));
        let mut last = 200;
        for i in 0..=(MAX_DATA_BYTES / CHUNK_BYTES) {
            last = st
                .handle("t", "put", &uri("put", &format!("n={n}&i={i}&d={chunk}")))
                .0;
            if last != 200 {
                break;
            }
        }
        assert_eq!(last, 413);
        assert!(rx.await.unwrap().unwrap_err().contains("more data"));
        // An oversized single chunk is refused too.
        let st = ToolDataState::default();
        let (n, _rx) = st.begin("t", Job::Export).unwrap();
        let chunk = enc(&B64.encode(vec![b'x'; CHUNK_BYTES + 1]));
        assert_eq!(
            st.handle("t", "put", &uri("put", &format!("n={n}&i=0&d={chunk}")))
                .0,
            400
        );
    }

    #[tokio::test]
    async fn the_page_reports_failure_and_bad_data() {
        let st = ToolDataState::default();
        let (n, rx) = st.begin("t", Job::Clear).unwrap();
        st.handle(
            "t",
            "done",
            &uri(
                "done",
                &format!("n={n}&ok=0&error={}", enc("Quota\nexceeded")),
            ),
        );
        let e = rx.await.unwrap().unwrap_err();
        assert!(e.contains("Quotaexceeded"), "{e}");

        let st = ToolDataState::default();
        let (n, rx) = st.begin("t", Job::Export).unwrap();
        st.handle(
            "t",
            "put",
            &uri(
                "put",
                &format!("n={n}&i=0&d={}", enc(&B64.encode(b"[1,2]"))),
            ),
        );
        st.handle("t", "done", &uri("done", &format!("n={n}&ok=1")));
        assert!(rx.await.unwrap().is_err());
    }

    #[test]
    fn the_page_has_no_room_for_injection() {
        let html = page_html("abc123", "export");
        assert!(html.contains("const N = 'abc123', JOB = 'export'"));
        assert!(!html.contains("{NONCE}") && !html.contains("{JOB}") && !html.contains("{CHUNK}"));
    }

    #[tokio::test]
    async fn while_a_job_runs_the_window_gets_only_sanctums_page() {
        let st = ToolDataState::default();
        // No job: the request goes to the tool as usual.
        assert!(st
            .respond("t", "index.html", "sanctum-tool://tool-t/index.html")
            .is_none());

        let (n, _rx) = st.begin("t", Job::Clear).unwrap();
        let page = st
            .respond(
                "t",
                "__sanctum/v1/data/page",
                &uri("page", &format!("n={n}")),
            )
            .unwrap();
        assert_eq!(page.status(), 200);
        let csp = page.headers()["Content-Security-Policy"].to_str().unwrap();
        assert!(csp.contains(&format!("'nonce-{n}'")));
        assert!(String::from_utf8_lossy(page.body()).contains("JOB = 'clear'"));
        // Without the nonce, no page.
        assert_eq!(
            st.respond("t", "/__sanctum/v1/data/page", &uri("page", "n=x"))
                .unwrap()
                .status(),
            403
        );
        // The tool's files and the smart card bridge are not served meanwhile.
        for path in [
            "index.html",
            "",
            "__sanctum/v1/readers",
            "__sanctum/v1/data/other",
        ] {
            let r = st.respond("t", path, "sanctum-tool://tool-t/x").unwrap();
            assert_eq!(r.status(), 404, "{path}");
        }
        // Operations go through, as JSON.
        let r = st
            .respond(
                "t",
                "__sanctum/v1/data/done",
                &uri("done", &format!("n={n}&ok=1")),
            )
            .unwrap();
        assert_eq!(r.status(), 200);
        assert!(r.headers()["Content-Type"]
            .to_str()
            .unwrap()
            .starts_with("application/json"));
        // Another tool is untouched.
        assert!(st
            .respond("u", "index.html", "sanctum-tool://tool-u/")
            .is_none());
    }

    #[test]
    fn the_feature_is_off_on_windows_only() {
        assert_eq!(SUPPORTED, !cfg!(windows));
    }
}
