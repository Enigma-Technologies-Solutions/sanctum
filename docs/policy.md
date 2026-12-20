# Organisation policy

For IT and security teams. A policy file lets you say what Sanctum may not do on a machine:
"only these reviewed tools may open", "tools can only come from a registry", "no Create".
It needs no signing keys, no registry and no server.

The full design, including the controls still to come, is in
[enterprise-trust.md](enterprise-trust.md). This page covers what is built.

## The rule: a policy only restricts

Every field takes something away. None adds anything. A policy never approves a capability,
installs a tool, adds a registry, trusts a signer or turns Create on. Users still approve
each capability themselves.

A field you leave out restricts nothing. All fields you set apply together.

## Where the file goes

| OS | Path |
|---|---|
| macOS | `/Library/Application Support/Sanctum/policy.json` |
| Linux | `/etc/sanctum/policy.json` |
| Windows | `%ProgramData%\Sanctum\policy.json` |

The path cannot be changed with an environment variable, a flag or a setting. A setting the
user controls would not be a policy.

On macOS and Linux the file must be owned by root and not writable by group or others
(`sudo chown root:wheel policy.json && sudo chmod 644 policy.json` on macOS; `root:root` on
Linux). Otherwise it is rejected, as described below. On Windows, protect the `Sanctum`
folder with an ACL that lets only administrators write. Sanctum does not inspect Windows
ACLs yet; that comes with Windows support for the rest of the design.

Sanctum reads the file again on every check (opening a tool, adding one, every Create
command), so a change applies without a restart. Windows that are already open are not
closed. A Create session that is already open ends at its next message.

The `sanctum` command line reads the same file with the same code: `sanctum add` refuses
what the app refuses ([cli.md](cli.md)).

## Format

```json
{
  "schema_version": 2,
  "pinned_checksums": [
    "sha256:1175b0ac0a575996e035ff33543617585d63b2e544d8e493543ce6b3a37adb36"
  ],
  "allowed_sources": ["registry", "bundle"],
  "create": "off"
}
```

| Field | Values | What it takes away |
|---|---|---|
| `schema_version` | `1` or `2` | Nothing. `1` allows only `pinned_checksums`, so files written for earlier versions keep working. A higher number than this Sanctum knows blocks everything and asks for an update. |
| `pinned_checksums` | `sha256:` plus 64 hex digits, any case | Only these exact files open. Others can still be added, but will not open. An empty list: nothing opens. |
| `allowed_sources` | any of `"registry"`, `"bundle"`, `"html"` | The ways a tool may be **added**. `registry`: installing from a registry, including `sanctum://install` links. `bundle`: opening a `.sanctum` file, and `sanctum add`. `html`: an HTML file, a paste, a new version from HTML, and Create's "Add to library". An empty list: nothing can be added. |
| `create` | `"off"` | Create (building apps with Codex) cannot be turned on, and acts as off if it was on: no window, no session, no preview, no add. Settings shows "Create is turned off by your organisation" instead of the switch. The sign-in and the downloaded Codex stay where they are; the user can still delete them in Settings, and removing them is otherwise your job. |

Unknown fields are errors, not ignored. That way an older Sanctum never skips a control it
does not understand. The fields designed in [enterprise-trust.md](enterprise-trust.md) but
not built yet (`allowed_signers`, `allowed_registries`, `revoked`, `deny_capabilities`) are
refused the same way, with "update Sanctum", so a machine is never less restricted than the
file says.

### Tools already in the library

`allowed_sources` stops new additions only. Tools already in the library keep opening.
`pinned_checksums` applies to every tool, whenever it was added: a tool that is not pinned
stays listed, with its data, and does not open. Nothing is deleted.

## Broken policy blocks everything

If the file exists but cannot be trusted, every tool is blocked from opening, nothing can be
added, Create is off, and the library and Settings show why. Causes: not valid JSON, unknown
field, wrong `schema_version`, a malformed value, wrong owner or permissions, a symbolic
link, or a file over 1 MiB. No file at all means no policy, and Sanctum behaves as it always
has. Delete the file to lift enforcement.

## What users see

- **Settings, Organisation policy** lists each rule in plain words and the file it came
  from. It never lists the pinned hashes.
- **Refusals** say the organisation's policy is the reason and which rule, and tell the user
  to ask their IT administrator. They do not list what is allowed.
- **Tools** cannot tell whether a policy exists. `window.sanctum.tool` reports a tool's own
  checksum, approvals and signature only.

## Getting the hash of a reviewed tool

In Sanctum, open the tool and read **Inspect, SHA-256**. Or from a copy of the file:

```bash
shasum -a 256 index.html          # macOS, Linux
certutil -hashfile index.html SHA256   # Windows
```

A new version of a tool is a different hash, so pinned tools do not update themselves: a
pin is a statement about exact bytes. For published tools you can also check where a file
came from with `gh attestation verify` (see registry.md, stage 0).

## Limits

- A user with administrator rights can change or remove the file. This is an organisation
  control, not protection against the machine's own administrator.
- Managed by file only. The macOS configuration profile, the Windows registry and Group
  Policy, signer and registry allow-lists, `revoked` and `deny_capabilities` are the next
  steps in [enterprise-trust.md](enterprise-trust.md).
