# The `sanctum` command line

`sanctum` checks and installs tools without opening the app. It runs the same scanner
Sanctum runs when a tool is added, and installs signed bundles with the same code the app
installs them with, so it refuses exactly what the app refuses. It never uses the network.

It is meant for three jobs:

- **Publishers** run it in CI, so a release that would ask users for more access than the
  last one fails the build instead of surprising people on the approval screen.
- **Administrators** run it on a `.sanctum` file before handing it out, to see who signed
  it and what it will ask for.
- **Administrators provisioning machines** run `sanctum add` to put signed tools into a
  user's library before or between launches of the app, and `sanctum list` to check what
  is there.

`scan` and `verify` read files only. `add` writes to a library; `list` opens one read-only.

## Install

From 0.6.0, every release carries the command for each platform, next to the app's
installers, with a `.sha256` file beside each archive:

| Platform | File |
| --- | --- |
| macOS, Apple silicon and Intel | `sanctum-cli-macos-universal.tar.gz` |
| Windows, x64 | `sanctum-cli-windows-x64.zip` |
| Linux, x86_64 | `sanctum-cli-linux-x86_64.tar.gz` |
| Linux, arm64 | `sanctum-cli-linux-arm64.tar.gz` |

The newest is always at
`https://github.com/Enigma-Technologies-Solutions/sanctum/releases/latest/download/<file>`.
On macOS the binary is signed and notarized like the app. For example, on Linux x86_64:

```bash
base=https://github.com/Enigma-Technologies-Solutions/sanctum/releases/latest/download
curl -LO "$base/sanctum-cli-linux-x86_64.tar.gz" -LO "$base/sanctum-cli-linux-x86_64.tar.gz.sha256"
sha256sum -c sanctum-cli-linux-x86_64.tar.gz.sha256
tar xzf sanctum-cli-linux-x86_64.tar.gz
sudo install sanctum /usr/local/bin/
sanctum --version
```

Or build it from a checkout with Rust 1.88 or newer:

```bash
cargo install --path src-tauri/crates/sanctum-cli
sanctum --version
```

## `sanctum scan`

```bash
sanctum scan FILE [--json] [--declared JSON|JSONFILE] [--baseline FILE]
```

Lists what a tool appears to use: camera, microphone, location, notifications, USB, serial,
HID, Bluetooth, storage, the network hosts it contacts and the smart card applets it talks
to. `FILE` is an `.html` file or a `.sanctum` bundle (the HTML inside it is scanned).

```text
$ sanctum scan weather.html
Weather
sha256:3f1c...

Asks for:
  read/write local browser storage
  contact: api.example.com
```

The scan is a static reading of the file. It is advisory, as it is in the app: the sandbox
is what enforces access, and a tool gets nothing until the user approves it.

### Failing a build that asks for more

With `--declared`, the scan must find nothing outside the list. The list uses the scanner's
own JSON shape, inline or from a file:

```bash
sanctum scan dist/index.html --declared '["storage", {"net": ["api.example.com"]}]'
sanctum scan dist/index.html --declared declared.json
```

With `--baseline`, the scan must find nothing the previous release did not already use.
Asking for less is always fine:

```bash
sanctum scan dist/index.html --baseline releases/1.4.0/index.html
```

Either way the command exits 1 and lists what is not covered:

```text
Not covered by the baseline:
  use your camera
  contact: b.example.com
```

## `sanctum verify`

```bash
sanctum verify FILE.sanctum [--json] [--anchor KEYID=NAME ...] [--allow-unanchored] [--now UNIX]
```

Checks a bundle the way Sanctum does before it installs one:

1. The signature is valid and the HTML matches the signed checksum.
2. The signer is a trusted publisher: a trust anchor, or a key holding a valid certificate
   from one.
3. The scan finds nothing the publisher did not declare.

By default it trusts the same keys as the app (the Enigma Technologies Solutions root).
`--anchor` replaces them, for a private registry with its own root:

```bash
sanctum verify tool.sanctum --anchor "ed25519:AbC...=Example Ltd"
```

A bundle with a valid signature from a key no anchor vouches for fails unless you pass
`--allow-unanchored`. Sanctum would still install it, shown as from an unknown signer, so
the flag exists for that case, but a check before distribution should normally require a
known publisher.

`--now` sets the time used for certificate validity, for reproducible checks.

## `sanctum add`

```bash
sanctum add FILE.sanctum [--library DIR] [--json] [--allow-unanchored] [--replace-publisher NEWKEY]
```

Installs a signed bundle into a library. It is the app's own install, run without the
window, so it makes every check the app makes, in the same code:

1. The signature is valid and the HTML matches the signed checksum.
2. The scan finds nothing the publisher did not declare.
3. An app already in the library is not moved backwards, and a version already installed
   cannot come back with different contents.
4. An update comes from the key that signed the installed app (the publisher pin).

A tool added this way is stored exactly as if the user had opened the file in Sanctum. It
has no approvals: the app asks the user the first time the tool needs anything. Adding the
same bundle again succeeds and changes nothing, so a provisioning script can run it on
every login.

```text
$ sanctum add sh.enigma.otp-vault-1.0.3.sanctum
Added Enigma OTP Vault for Sanctum 1.0.3
app id     sh.enigma.otp-vault
tool id    5d25da81-...
signed by  Enigma Technologies Solutions (trusted publisher)
library    /Users/ana/Library/Application Support/sh.enigma.sanctum

Asks for:
  read/write local browser storage
  talk to your smart card: OATH (TOTP/HOTP) [a0000005272101]

It has no approvals: Sanctum asks the user the first time it needs any.
```

`add` trusts only the keys built into Sanctum. There is no `--anchor`: the library would
record a publisher as verified that the app itself does not recognise. A bundle from a key
no built-in anchor vouches for, such as one from a private registry's own root, is refused
unless you pass `--allow-unanchored`. It is then recorded as from an unknown signer, just as
the app records it. A refused bundle creates nothing: the signature and the signer are
checked before the library is opened.

There is no `--now` either: certificates are checked against the real clock.

### Under an organisation policy

`add` reads the machine's organisation policy with the same code as the app
([policy.md](policy.md)). When the policy does not allow adding from a `.sanctum` file
(`allowed_sources` without `"bundle"`), or the policy file is broken, `add` refuses with code
`policy` and creates nothing. No flag skips it, and the file's location cannot be changed.

### When an update is signed by another key

If the library already has the app and the file is signed by a different key, `add` refuses
it, names both publishers and both keys, and changes nothing:

```text
NOT INSTALLED: Enigma OTP Vault for Sanctum is installed from another publisher.

  installed  Enigma Technologies Solutions
             key ed25519:9Xr...
  this file  an unknown publisher
             key ed25519:Qm4...

Nothing was changed. To replace the tool anyway (it keeps its data and loses its
approvals), run again with --replace-publisher ed25519:Qm4...
```

In the app this choice is made on a screen that names both keys. Here you make it by typing
the new key: `--replace-publisher NEWKEY` installs the update only when `NEWKEY` is the key
that signed the file, and any other key is a usage error. The tool keeps its id and so the
data it saved; its approvals are removed, because the user gave them to the old publisher.

## `sanctum list`

```bash
sanctum list [--library DIR] [--json]
```

Lists the tools in a library, most recently changed first:

```text
$ sanctum list
Library: /Users/ana/Library/Application Support/sh.enigma.sanctum

NAME                          VERSION  PUBLISHER                      APP ID               TOOL ID
Enigma OTP Vault for Sanctum  1.0.3    Enigma Technologies Solutions  sh.enigma.otp-vault  5d25da81-...
Scratch                       v2       not signed                     -                    1a9e0c4f-...
```

A signed tool shows the version its publisher gave it; a tool added from a loose file shows
how many versions it has (`v2`). `list` opens the database read-only and runs no migrations,
so it is safe while the app is open. A folder with no library is an error (exit 2); `list`
never creates one.

## Which library

`add` and `list` work on, in order:

1. `--library DIR`
2. the `SANCTUM_LIBRARY` environment variable, when it is set and not empty
3. the folder the app uses for the user running the command:

| Platform | Library |
|---|---|
| macOS | `~/Library/Application Support/sh.enigma.sanctum` |
| Linux | `$XDG_DATA_HOME/sh.enigma.sanctum`, else `~/.local/share/sh.enigma.sanctum` |
| Windows | `%APPDATA%\sh.enigma.sanctum` (the roaming profile) |

This is the folder Tauri gives the app (`app_data_dir`), worked out the same way.

`add` creates the library if there is none yet, the way the app does on its first launch,
so a new account can be provisioned before anyone opens Sanctum.

Run `add` as the user who owns the library. Run as root or as another account, it writes
files that account owns, and the app may not be able to update them.

The app can be open while `add` runs. SQLite lets them share the database, and `add` waits
up to five seconds if the app is writing. An open app does not watch the database: it
shows the new tool the next time it reloads its library, which it does when it starts and
after any change made in the app itself.

## Output and exit status

`--json` prints one JSON object. `scan` gives `file`, `checksum`, `name`, `bundle`,
`capabilities` (scanner shape), `summary` (plain language), and with `--declared` or
`--baseline` also `ok` and `undeclared`. `verify` gives `ok`, `app_id`, `name`, `version`,
`checksum`, `issued_at`, `signer`, `trust`, `declared`, `capabilities`, `summary`,
`undeclared` and `problems`, or `ok: false` with `error` when the signature does not hold.

`add` gives `ok`, `library`, `tool_id`, `new_tool`, `app_id`, `name`, `version`, `checksum`,
`publisher` (`key`, `name`, `trust`), `capabilities`, `summary` and `warnings`. A refusal gives
`ok: false`, a `code` (`invalid`, `unanchored`, `publisher_changed` or `refused`) and `error`;
`publisher_changed` also gives `publisher_change` with both keys and publishers.

`list` gives `library` and `tools`, each with `tool_id`, `name`, `app_id`, `version`,
`version_count`, `checksum`, `publisher` (or `null` for a tool from a loose file), `origin`,
`capabilities`, `approvals` and `updated_at`.

| Status | Meaning |
|---|---|
| 0 | Every check passed |
| 1 | A check failed: undeclared or new capabilities, a bad signature, an untrusted signer, a downgrade, an update signed by another key |
| 2 | The command could not run: bad arguments, a file that is missing, too large, not text or not a bundle, no library for `list`, or a `--replace-publisher` key that did not sign the file |

## Not yet

Exporting a tool's data from the command line. In the app, Inspect's Data tab does it (see
`docs/tool-data.md`). See issue #8.
