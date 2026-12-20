// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

//! Organisation policy (docs/enterprise-trust.md, docs/policy.md).
//!
//! An administrator puts a read-only `policy.json` at a fixed system path. It lists things this
//! machine may not do. The app and the `sanctum` command line read it through this crate, so
//! both enforce the same rules with the same code.
//!
//! Rules that shape this crate:
//!
//! 1. **A policy only restricts.** Every field takes something away; none adds anything. A
//!    policy never approves a capability, installs a tool, trusts a signer or turns Create on.
//! 2. **Fail closed.** A policy file that exists but cannot be trusted (unreadable, bad JSON,
//!    unknown field, newer schema, wrong owner, bad value) blocks every tool, every addition
//!    and Create, with a message saying why. No file at all means no policy.
//! 3. **Unknown fields are errors.** A control this build does not understand must not be
//!    skipped. Fields designed but not built yet are refused with "update Sanctum" for the
//!    same reason.
//! 4. **Checks use facts Sanctum verified**: the hash that just passed the integrity check, the
//!    way the tool is actually arriving. Never what a file or a registry says about itself.
//! 5. **More than one source combines so the stricter wins** ([`combine`]). Adding a source can
//!    only take more away.
//!
//! Built so far: `pinned_checksums` (stage 2a), `allowed_sources` and `create` (stage 2b,
//! step 1). `allowed_signers`, `allowed_registries`, `revoked` and `deny_capabilities` are
//! designed and come in later steps.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The newest `schema_version` this build reads. Version 1 files (pinned checksums only) keep
/// working.
pub const SUPPORTED_SCHEMA: u32 = 2;
const MAX_POLICY_BYTES: u64 = 1024 * 1024;

/// Fields in the design that this build does not enforce yet. A policy that sets one is
/// refused, so a machine is never less restricted than its administrator wrote.
const NOT_YET_BUILT: &[&str] = &[
    "allowed_signers",
    "allowed_registries",
    "revoked",
    "deny_capabilities",
];

/// The sentence every refusal ends with: the person cannot change the policy, so say whom to
/// ask, not how to get round it.
const ASK: &str = "Ask your IT administrator if you need it.";

/// A way a tool reaches the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Installed from a registry, including `sanctum://install` links.
    Registry,
    /// A signed `.sanctum` file opened in the app, or `sanctum add`.
    Bundle,
    /// An HTML file, a paste, a new version from HTML, and Create's "Add to library".
    Html,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Registry, Source::Bundle, Source::Html];

    pub fn as_str(self) -> &'static str {
        match self {
            Source::Registry => "registry",
            Source::Bundle => "bundle",
            Source::Html => "html",
        }
    }

    /// Plain words for the person ("from a registry").
    fn phrase(self) -> &'static str {
        match self {
            Source::Registry => "from a registry",
            Source::Bundle => "from a .sanctum file",
            Source::Html => "from an HTML file, a paste or Create",
        }
    }
}

/// `create` takes a string, not a boolean, so a later value does not need a new field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CreateRule {
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub schema_version: u32,
    /// `sha256:<64 hex>` values. `None`: not in use. `Some(vec![])`: nothing may run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_checksums: Option<Vec<String>>,
    /// The ways a tool may be added. `None`: any. `Some(vec![])`: nothing can be added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_sources: Option<Vec<Source>>,
    /// `Some(Off)`: Create cannot be turned on, and acts as off if it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create: Option<CreateRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyState {
    /// No policy. Sanctum behaves exactly as without one.
    Absent,
    /// A valid policy, and where it came from (for Settings).
    Active { policy: Policy, from: Vec<String> },
    /// A policy source exists but cannot be trusted. Everything the policy governs is blocked.
    Invalid(String),
}

impl PolicyState {
    /// A valid policy from one named source. Mostly for tests.
    pub fn active(policy: Policy, from: impl Into<String>) -> Self {
        PolicyState::Active {
            policy,
            from: vec![from.into()],
        }
    }
}

// ── Reading ───────────────────────────────────────────────────────────────────

/// Where the administrator-managed policy file lives. Deliberately not configurable by
/// environment variable or flag: a setting the user controls is not an organisation policy.
pub fn policy_path() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from(
            "/Library/Application Support/Sanctum/policy.json",
        ))
    }
    #[cfg(target_os = "linux")]
    {
        Some(PathBuf::from("/etc/sanctum/policy.json"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("ProgramData")
            .map(|p| PathBuf::from(p).join("Sanctum").join("policy.json"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Load the system policy. Callers read it on every check, so a change applies without a
/// restart.
pub fn load() -> PolicyState {
    match policy_path() {
        Some(p) => load_from(&p, true),
        None => PolicyState::Absent,
    }
}

/// `require_admin_owned`: on Unix, refuse a file that is not owned by root or that group or
/// others can write. Tests turn it off because they write into a temporary folder. On Windows
/// the protection is the ACL on `%ProgramData%\Sanctum`, which Sanctum does not inspect yet
/// (docs/policy.md).
pub fn load_from(path: &Path, require_admin_owned: bool) -> PolicyState {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return PolicyState::Absent,
        Err(e) => return invalid(path, format!("cannot be read ({e})")),
    };
    if !meta.file_type().is_file() {
        return invalid(path, "is not a regular file".into());
    }
    if meta.len() > MAX_POLICY_BYTES {
        return invalid(path, "is too large".into());
    }
    #[cfg(unix)]
    if require_admin_owned {
        use std::os::unix::fs::MetadataExt;
        if let Some(why) = ownership_problem(meta.uid(), meta.mode()) {
            return invalid(path, why.into());
        }
    }
    #[cfg(not(unix))]
    let _ = require_admin_owned;

    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return invalid(path, format!("cannot be read ({e})")),
    };
    match parse(&text) {
        Ok(policy) => PolicyState::active(policy, path.display().to_string()),
        Err(why) => invalid(path, why),
    }
}

/// Why a policy file with this owner and mode cannot be trusted as admin-managed, if so.
/// Pure so the rule is testable without creating root-owned files.
#[cfg(unix)]
pub fn ownership_problem(uid: u32, mode: u32) -> Option<&'static str> {
    if uid != 0 {
        Some("is not owned by root")
    } else if mode & 0o022 != 0 {
        Some("is writable by group or others")
    } else {
        None
    }
}

fn invalid(path: &Path, why: String) -> PolicyState {
    PolicyState::Invalid(format!("The policy file {} {why}.", path.display()))
}

/// Parse one policy document. The error completes the sentence "The policy file … ".
pub fn parse(text: &str) -> Result<Policy, String> {
    let raw: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("is not valid JSON ({e})"))?;
    let obj = raw
        .as_object()
        .ok_or_else(|| "is not a JSON object".to_string())?;
    let version = obj.get("schema_version").and_then(|v| v.as_u64());
    if let Some(v) = version {
        if v > u64::from(SUPPORTED_SCHEMA) {
            return Err(format!(
                "uses schema version {v}, but this Sanctum understands up to version {SUPPORTED_SCHEMA}; update Sanctum"
            ));
        }
    }
    if let Some(f) = NOT_YET_BUILT.iter().find(|f| obj.contains_key(**f)) {
        return Err(format!(
            "sets {f}, which this version of Sanctum cannot enforce yet; update Sanctum"
        ));
    }
    let policy: Policy =
        serde_json::from_value(raw).map_err(|e| format!("is not a valid policy ({e})"))?;
    match policy.schema_version {
        1 => {
            if policy.allowed_sources.is_some() || policy.create.is_some() {
                return Err(
                    "uses schema version 1, which allows only pinned_checksums; set schema_version to 2"
                        .into(),
                );
            }
        }
        2 => {}
        v => return Err(format!("uses schema version {v}, which does not exist")),
    }
    if let Some(list) = &policy.pinned_checksums {
        for entry in list {
            if normalise(entry).is_none() {
                return Err(format!(
                    "has an invalid entry in pinned_checksums ({entry:?}); expected sha256: followed by 64 hex digits"
                ));
            }
        }
    }
    Ok(policy)
}

/// `sha256:<64 hex>` (any case) to lowercase hex, or `None` if malformed.
fn normalise(entry: &str) -> Option<String> {
    let hex = entry.trim().strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

// ── More than one source ──────────────────────────────────────────────────────

/// Combine two policy sources so the stricter wins, field by field. Allow-lists keep only the
/// entries both allow (or the one that is set); `create` is off if either turns it off. An
/// invalid source blocks everything whatever the other says. Absent is the identity.
pub fn combine(a: PolicyState, b: PolicyState) -> PolicyState {
    match (a, b) {
        (PolicyState::Invalid(x), PolicyState::Invalid(y)) => {
            PolicyState::Invalid(format!("{x} {y}"))
        }
        (PolicyState::Invalid(x), _) | (_, PolicyState::Invalid(x)) => PolicyState::Invalid(x),
        (PolicyState::Absent, s) | (s, PolicyState::Absent) => s,
        (
            PolicyState::Active {
                policy: p,
                from: mut fa,
            },
            PolicyState::Active {
                policy: q,
                from: fb,
            },
        ) => {
            fa.extend(fb);
            let pins = intersect(
                p.pinned_checksums.map(|l| norm_all(&l)),
                q.pinned_checksums.map(|l| norm_all(&l)),
            )
            .map(|l| l.into_iter().map(|h| format!("sha256:{h}")).collect());
            PolicyState::Active {
                policy: Policy {
                    schema_version: p.schema_version.max(q.schema_version),
                    pinned_checksums: pins,
                    allowed_sources: intersect(p.allowed_sources, q.allowed_sources),
                    create: p.create.or(q.create),
                },
                from: fa,
            }
        }
    }
}

fn norm_all(list: &[String]) -> Vec<String> {
    list.iter().filter_map(|e| normalise(e)).collect()
}

fn intersect<T: PartialEq>(a: Option<Vec<T>>, b: Option<Vec<T>>) -> Option<Vec<T>> {
    match (a, b) {
        (None, x) | (x, None) => x,
        (Some(a), Some(b)) => {
            let mut out: Vec<T> = Vec::new();
            for x in a {
                if b.contains(&x) && !out.contains(&x) {
                    out.push(x);
                }
            }
            Some(out)
        }
    }
}

// ── Checks ────────────────────────────────────────────────────────────────────

fn blocked(why: &str) -> String {
    format!("Your organisation's policy could not be applied, so this is blocked. {why}")
}

/// What Sanctum itself verified about a tool that is about to be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddFacts {
    pub source: Source,
}

/// May a tool arriving this way be added to the library? Called before anything is fetched or
/// written.
pub fn check_add(state: &PolicyState, facts: AddFacts) -> Result<(), String> {
    match state {
        PolicyState::Absent => Ok(()),
        PolicyState::Invalid(why) => Err(blocked(why)),
        PolicyState::Active { policy, .. } => match &policy.allowed_sources {
            None => Ok(()),
            Some(list) if list.contains(&facts.source) => Ok(()),
            Some(list) if list.is_empty() => Err(format!(
                "Your organisation's policy does not allow adding tools on this computer. {ASK}"
            )),
            Some(_) => Err(format!(
                "Your organisation's policy does not allow adding tools {}. {ASK}",
                facts.source.phrase()
            )),
        },
    }
}

/// May a tool whose verified SHA-256 is `sha_hex` (bare hex) run?
pub fn check_run(state: &PolicyState, sha_hex: &str) -> Result<(), String> {
    match state {
        PolicyState::Absent => Ok(()),
        PolicyState::Invalid(why) => Err(format!(
            "Your organisation's policy could not be applied, so tools are blocked. {why}"
        )),
        PolicyState::Active { policy, .. } => match &policy.pinned_checksums {
            None => Ok(()),
            Some(list) => {
                let want = sha_hex.to_ascii_lowercase();
                if list.iter().filter_map(|e| normalise(e)).any(|h| h == want) {
                    Ok(())
                } else {
                    Err(format!(
                        "Your organisation's policy only allows approved tools, and this version (sha256:{sha_hex}) is not on the list."
                    ))
                }
            }
        },
    }
}

/// May Create (building apps with Codex) run? Checked by every agent command.
pub fn create_allowed(state: &PolicyState) -> Result<(), String> {
    match state {
        PolicyState::Absent => Ok(()),
        PolicyState::Invalid(why) => Err(blocked(why)),
        PolicyState::Active { policy, .. } => match policy.create {
            None => Ok(()),
            Some(CreateRule::Off) => Err(format!(
                "Building apps is turned off by your organisation. {ASK}"
            )),
        },
    }
}

// ── Status for the interface ──────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyStatus {
    /// A policy source is present, valid or not.
    pub managed: bool,
    /// Number of pinned checksums, when pinning is in use.
    pub pinned_count: Option<usize>,
    /// The ways a tool may be added, when limited (`registry`, `bundle`, `html`).
    pub allowed_sources: Option<Vec<Source>>,
    /// Create is turned off by the policy.
    pub create_off: bool,
    /// Each rule in plain words, for Settings. Never lists allowed hashes or keys.
    pub rules: Vec<String>,
    /// The files or profiles the policy came from.
    pub from: Vec<String>,
    /// Why the policy cannot be applied. Everything it governs is blocked while this is set.
    pub error: Option<String>,
}

pub fn status(state: &PolicyState) -> PolicyStatus {
    match state {
        PolicyState::Absent => PolicyStatus {
            managed: false,
            pinned_count: None,
            allowed_sources: None,
            create_off: false,
            rules: vec![],
            from: vec![],
            error: None,
        },
        PolicyState::Invalid(why) => PolicyStatus {
            managed: true,
            pinned_count: None,
            allowed_sources: None,
            create_off: true,
            rules: vec![],
            from: vec![],
            error: Some(why.clone()),
        },
        PolicyState::Active { policy, from } => PolicyStatus {
            managed: true,
            pinned_count: policy.pinned_checksums.as_ref().map(|l| l.len()),
            allowed_sources: policy.allowed_sources.clone(),
            create_off: policy.create.is_some(),
            rules: rules(policy),
            from: from.clone(),
            error: None,
        },
    }
}

fn rules(p: &Policy) -> Vec<String> {
    let mut out = Vec::new();
    match &p.pinned_checksums {
        Some(l) if l.is_empty() => out.push("No tools can open.".to_string()),
        Some(l) => out.push(format!(
            "Only approved tools can open ({} approved {}).",
            l.len(),
            if l.len() == 1 { "version" } else { "versions" }
        )),
        None => {}
    }
    match &p.allowed_sources {
        Some(l) if l.is_empty() => out.push("No tools can be added.".to_string()),
        Some(l) => {
            let ways: Vec<&str> = Source::ALL
                .iter()
                .filter(|s| l.contains(s))
                .map(|s| s.phrase())
                .collect();
            out.push(format!("Tools can only be added {}.", join_or(&ways)));
        }
        None => {}
    }
    if p.create.is_some() {
        out.push("Building apps (Create) is turned off.".to_string());
    }
    out
}

fn join_or(parts: &[&str]) -> String {
    match parts {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests;
