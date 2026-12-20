# Enterprise trust: the organisation policy (design)

Status: **design, decisions settled 2026-12-16** (see "Decisions" at the end). Step 1 of
"Order of work" is built: `crates/sanctum-policy`, schema 2, combining, `allowed_sources` and
`create: "off"` ([policy.md](policy.md) is the administrator guide). Steps 2 to 5 are not. It closes the rest of issue #9 and adds the control organisations ask for next:
turning Create off.

Read with [policy.md](policy.md) (what is built today), [registry-format.md](registry-format.md)
(signed bundles, signed index, revocations), [white-label.md](white-label.md) and the
[threat model](security-review-threat-model.md).

## Where issue #9 stands

Issue #9 asked for three things. Two are built:

| Asked for | Where it is | Status |
|---|---|---|
| Pinned checksums in a read-only policy file | `policy.rs`, enforced in `open_tool_window` and the draft preview | Built (stage 2a, [policy.md](policy.md)) |
| Signed manifests | `crates/sanctum-bundle`: Ed25519 statements, publisher certificates under a root | Built (0.2.0) |
| Signed registry index | `registry/`: signed `index.json` with `serial` and `expires`, signed `revocations.json` | Built (0.2.0; revocations 90 days since #78) |

What is left is the part the 2026-11-13 status comment names as still open: a policy that
uses those signatures. An organisation must be able to say "only tools signed by these keys",
"only from these registries", "no files from anywhere else", and now "no Create". This
document designs that, stage 2b in [registry.md](registry.md).

## The rule: a policy only restricts

A policy is a list of things this machine may not do. Every field takes something away.
None adds anything. Concretely, a policy can never:

- approve a capability, or pre-approve one for a publisher or an app;
- install, update or add a tool, or add a registry;
- make a signer trusted, show a tool as "Verified", or stand in for a trust anchor;
- turn Create on, or turn back on anything the user turned off;
- loosen another policy source on the same machine (see "More than one source");
- delete a tool, its data or its approvals;
- make Sanctum contact the network.

This is stricter than the stage 2 sketch in [registry.md](registry.md), which proposed
`grants` (capabilities pre-approved per publisher) and a `required` list that installs tools
without a click. Both are grants. They are dropped (decision 1). Rule 5
of registry.md, "auto-load is not auto-approve", still holds; this design simply does not
auto-load either.

Why restrict-only: a restriction that goes wrong makes a tool fail to open, and the message
says why. A grant that goes wrong gives a tool access nobody looked at. The policy file is
also the one input an attacker with local admin rights can write, and a restrict-only format
caps what that attacker gains from it at "deny service", which they could do anyway.

## What an administrator writes

One JSON object, the same shape whatever delivers it.

```json
{
  "schema_version": 2,
  "pinned_checksums": [
    "sha256:1175b0ac0a575996e035ff33543617585d63b2e544d8e493543ce6b3a37adb36"
  ],
  "allowed_sources": ["registry", "bundle"],
  "allowed_signers": ["ed25519:<base64url public key>"],
  "allowed_registries": [
    { "id": "registry:com.example.tools", "key": "ed25519:<base64url public key>" },
    { "id": "registry:sh.enigma.public" }
  ],
  "revoked": "block",
  "deny_capabilities": ["smartcard", "usb"],
  "create": "off"
}
```

Every field except `schema_version` is optional. A field that is left out restricts nothing.
All fields apply together: a tool must pass every one that is present.

| Field | Values | What it takes away | Checked when |
|---|---|---|---|
| `schema_version` | `1` or `2` | Nothing. `1` allows only `pinned_checksums`, so files written for 2a keep working. | Load |
| `pinned_checksums` | `sha256:` + 64 hex | Unchanged from 2a: only these exact files run. Empty list: nothing runs. | Open |
| `allowed_sources` | subset of `"registry"`, `"bundle"`, `"html"` | The ways a tool may be **added**. `registry`: install from a registry, including `sanctum://install` links. `bundle`: opening a `.sanctum` file, and `sanctum add` (#8). `html`: an HTML file, a paste, and Create's "Add to library". Empty list: nothing can be added. | Add |
| `allowed_signers` | `ed25519:` key ids | Only tools from a signed bundle whose publisher key, or the root that certified it, is listed. Unsigned tools are refused, whatever their source. Empty list: nothing runs. | Add and open |
| `allowed_registries` | `{ "id", "key"? }` | Registries the user may add and install from. With `key`, the index signer must be that exact key. Without, the signer must be anchored (a compiled-in root). Any other registry cannot be added, and tools from one already added cannot be installed. Empty list: no registries. | Add registry, install |
| `revoked` | `"block"` | A version withdrawn by any registry the user added is refused, not only one withdrawn by a built-in registry. Today a user-pinned registry's withdrawal only warns. | Install and open |
| `deny_capabilities` | scanner names: `camera`, `microphone`, `geolocation`, `notifications`, `usb`, `serial`, `hid`, `bluetooth`, `storage`, `net`, `smartcard` | These cannot be approved, and approvals already given for them are not applied when a tool opens. Stored approvals are kept, so lifting the policy restores them. A tool still opens, without that access. | Approve and open |
| `create` | `"off"` | Create cannot be turned on. If it is on, it acts as off: no window, no session, no draft preview, no add. The sign-in and the downloaded Codex stay where they are; removing them is the administrator's job. | Every agent command |

Rules for the format:

- Unknown fields are errors, as in 2a. A control this build does not understand must not be
  skipped.
- A `schema_version` 2 file given to a Sanctum that knows only 1 blocks every tool and says
  "update Sanctum". That is 2a behaviour and stays. Administrators update the fleet first.
- Key ids use the same `ed25519:<base64url>` form as bundles and registries. `sanctum verify`
  prints a bundle's publisher key and chain, so an administrator copies it from there.
- `revoked` and `create` take one value today. They are strings, not booleans, so a later
  value (for example `create: "local-model-only"`) does not need a new field.

### What "added" and "open" mean for tools already in the library

A policy can arrive after tools were added. Add-time fields (`allowed_sources`,
`allowed_registries`) stop new additions only. Open-time fields (`pinned_checksums`,
`allowed_signers`, `revoked`, `deny_capabilities`) also apply to tools already in the
library: they stay listed, with their data, and do not open, and the library says which rule
stops them. Nothing is deleted.

`allowed_signers` at open time cannot trust the database: a row saying "signed by key K" is
only a row. The check re-verifies the stored statement and signature in `bundle_provenance`
against the hash that just passed the integrity check, and walks the certificate chain to
the listed key. Today the chain is not stored, so the build adds a `chain` column; a tool
installed before that can only match a policy that lists its publisher key directly; to match
a policy that lists only a root, it is installed again (decision 5).

## Where Sanctum reads it

The location is fixed per platform. No environment variable, flag or setting moves it: a
setting the user controls is not a policy. This is unchanged from 2a.

| OS | Source | How it gets there | Checks before it counts |
|---|---|---|---|
| macOS | `/Library/Application Support/Sanctum/policy.json` | Any tool that writes files as root (Jamf script, Munki, `sudo cp`) | Regular file, not a link, owned by root, not group- or world-writable, at most 1 MiB (as today) |
| macOS | Configuration profile, payload type `sh.enigma.sanctum` | MDM (Jamf, Intune, Kandji, Mosyle) | Read with `CFPreferencesCopyAppValue`; a value counts only if `CFPreferencesAppValueIsForced` says it is managed, so a user's own `defaults write` is ignored |
| Linux | `/etc/sanctum/policy.json` | Ansible, Puppet, Chef, a package | Same file checks as macOS |
| Windows | `%ProgramData%\Sanctum\policy.json` | A script run as an administrator | Owner is SYSTEM or Administrators, and no write access for anyone else (new: 2a does not check the ACL) |
| Windows | `HKLM\SOFTWARE\Policies\Enigma\Sanctum` | Group Policy or Intune, with the ADMX template we ship | Machine hive only. `HKCU` is ignored: it is the user's. |

In a profile or the registry, each field is a value of the same name: a string list is a
plist array or a `REG_MULTI_SZ`, a number is an integer or a `REG_DWORD`, a string is a
string. `allowed_registries`, the one field made of objects, is written as one string per
registry, `registry:com.example.tools ed25519:<key>` (key optional). Sanctum turns either
form into the JSON object above and runs the same parser, so one set of rules and one set of
tests covers every source. We ship a sample `.mobileconfig`, a profile manifest for MDM
consoles that support custom schemas, and the ADMX and ADML files.

Bundle identifier and policy key follow the app identifier `sh.enigma.sanctum` and the
`Enigma` vendor key. A branded build changes them with the identifier
([white-label.md](white-label.md), section 1); the doc for that build must say so.

### More than one source

macOS and Windows can each have two. If more than one is present, they combine so the
stricter wins, field by field:

- allow-lists (`pinned_checksums`, `allowed_sources`, `allowed_signers`,
  `allowed_registries`): if both sources set one, only entries in both count; if one sets it,
  that one applies;
- `deny_capabilities`: the union;
- `revoked` and `create`: set if either sets it.

A source that is present but invalid blocks every tool, whatever the other says. This keeps
the restrict-only rule true across sources: adding a second source can only take more away.

### When it is read

On every check, as 2a does today: opening a tool, adding one, adding or installing from a
registry, approving, and every agent command. A change applies without a restart. A tool
window already open stays open; a Create session already open ends at its next message.

## Where each rule is enforced

`policy.rs` moves out of the app into a crate with no Tauri dependency
(`crates/sanctum-policy`), so the app and the `sanctum` command line (#8) read the same files
with the same code. It exposes three checks, each returning the reason a person reads:

| Check | Called from |
|---|---|
| `check_add(source, facts)` | `ingest_html*`, `ingest_from_clipboard`, `ingest_bundle_from_path`, `install_from_registry`, `install_all_from_registry`, `agent_add_draft`, `sanctum add` |
| `check_registry(id, signer)` | `add_registry`, `refresh_registry` (a registry that stops matching is kept but cannot be installed from), install |
| `check_run(sha, provenance, approvals)` | `open_tool_window` (after the integrity check, where 2a already calls it), `agent_preview_draft` |
| `create_allowed()` | `AgentState::enabled()`, so every agent command that calls `require_enabled` refuses, and `agent_set_enabled(true)` |

`facts` are what Sanctum itself verified: the source, the hash, and for a bundle the signer
key and chain. Never what a file or a registry claims about itself.

Add-time checks run before any download where the answer is already known (source,
registry), and again on the verified bundle before anything is written (signer).

## What people see

- **Settings, Organisation.** Shown when any source is present. Lists each rule in plain
  words ("Tools can only be added from registries", "Create is turned off by your
  organisation") and the file or profile it came from. When Create is off, its switch is
  replaced by that sentence.
- **Refusals** say the organisation's policy is the reason and which rule, but do not list
  the allowed keys or hashes: the person cannot change them, and the message should say whom
  to ask, not how to get round it.
- **Tools.** A tool's page (`sanctum.tool`, #7) does not learn whether a policy exists. It
  reports its own checksum, approvals and signature state only, so a policy never becomes
  something a tool can probe.

## How it is tested

Same approach as the registry: one description of the expected verdicts, checked by every
caller.

1. **Vectors.** `spec/policy/vectors.json` lists policy documents (JSON, and the plist and
   registry forms) with the verdict expected for each add, open, approve and Create case.
   The app crate and the CLI run all of them. Cases include every field alone, every pair
   that combines two sources, empty lists, schema 1 files, unknown fields, wrong types, keys
   in the wrong form, and a schema 2 file read by schema 1 rules.
2. **Combining.** A table test that, for each field, the combination of two sources is never
   looser than either one alone.
3. **Readers.** The plist-to-JSON and registry-to-JSON conversions are pure functions with
   fixture inputs. The macOS "is forced" check and the Windows ACL check sit behind small
   traits, so tests cover "user-set value ignored" and "writable by Users refused" without
   an MDM or a Windows machine. File ownership keeps its 2a pure test.
4. **Every entry point.** A test lists every command in `build.rs` that adds a tool, a
   registry or an approval, and fails if one does not call its policy check. This follows
   the F1 test that fails when a command is added without a permission, and the existing
   test that `open_tool_window` calls `check_run`.
5. **No override in releases.** Tests need a policy in a temporary folder. Only a debug build
   started by the end-to-end suite may read `SANCTUM_E2E_POLICY`, behind
   `cfg(debug_assertions)` like `SANCTUM_E2E_SOCKET` today. A test fails if the name appears
   outside that gate, and the release workflow checks the built binary does not contain it.
6. **End to end (macOS, CI).** With a policy: Create's switch is replaced and its window
   refuses to open; dropping an HTML file is refused when `html` is not allowed; an unsigned
   tool already in the library will not open under `allowed_signers`; a denied capability is
   not applied at open; a broken policy blocks every tool and Settings says why.
7. **By hand, before release.** A real configuration profile on a Mac (installed through an
   MDM or System Settings) and, when Windows ships, a GPO on a real Windows machine. The
   checklist goes in [testing.md](testing.md).

## Order of work

Each step is one pull request with its tests and its part of [policy.md](policy.md).

1. **Built.** Move `policy.rs` into `crates/sanctum-policy`; schema 2; combining;
   `allowed_sources`; `create: "off"`. The two most asked-for controls, no signature code.
   macOS and Linux files. The vectors are in `spec/policy/vectors.json`. Fields from later
   steps are refused with "update Sanctum" until their step lands. Adding a new version from
   HTML (`create_version`, `update_tool_from_*`) counts as the `html` source.
2. `allowed_signers`, `allowed_registries`, `revoked`, with the `chain` column in
   `bundle_provenance`.
3. The macOS configuration profile, with the sample `.mobileconfig` and profile manifest.
4. `deny_capabilities`.
5. Windows: the ACL check and the `HKLM\SOFTWARE\Policies` reader with ADMX, after F5 is
   fixed and tested on a real Windows machine (decision 3).

`sanctum add` (#8) calls `check_add` with the `bundle` source, from step 1.

## Documents this changes

- [policy.md](policy.md) becomes the administrator guide for all of the above.
- [registry.md](registry.md): stage 2 points here; `grants`, `required` and the "Delivered by
  org policy" column are marked superseded.
- [white-label.md](white-label.md): "Delivering a registry from a policy file is designed but
  not built" changes to say a policy can limit registries but never add one.
- The threat model gains: the policy file as an input (restrict-only, fail closed, fixed
  location, ownership checked), and a check that no tool window can read policy state.
- [cli.md](cli.md): `sanctum add` refuses what the policy refuses.

## Not in this design

- **Signing the policy.** registry.md proposed a policy signed by an organisation key pinned
  through MDM. The only parties who can write the locations above are root, an MDM and a
  machine administrator, and each of them could also replace the pinned key. A signature
  adds key management and no protection here. It becomes worth it only if policy ever
  arrives over a network (decision 4).
- **Policy that arrives from a registry or a server.** Sanctum never fetches policy.
- **Turning off the update check** and other network switches for air-gapped machines. Worth
  doing, separate issue.
- **Identity, audit, entitlements.** The paid control plane in registry.md, unchanged.

## Decisions

Settled 2026-12-16, each as suggested in review.

1. **No grants, no required installs.** `grants` and `required` are dropped from stage 2b, so
   a policy only restricts. If a customer needs them, they come back as a separate design
   with their own threat-model review.
2. **A registry key in the policy is only a constraint.** `allowed_registries[].key` narrows
   which signer is accepted. The user still adds the registry and confirms an unknown signer
   as today. Standing in for the user's pin would add trust, which a policy never does.
3. **macOS and Linux first.** Stage 2b ships for macOS and Linux, as #6 did. Windows (ACL
   check, `HKLM\SOFTWARE\Policies` reader, ADMX) is the last step, after F5 is fixed and
   tested on a real Windows machine. Pinned checksums keep working on Windows as today.
4. **No policy signature.** The organisation signing key is dropped from stage 2b. It is
   reconsidered only if policy ever arrives over a network.
5. **Tools installed before the `chain` column are installed again.** Under an
   `allowed_signers` that lists only a root, such a tool does not open until it is
   reinstalled. policy.md says so, and the refusal tells the person to install it again.
