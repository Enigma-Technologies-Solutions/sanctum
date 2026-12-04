# The `sanctum` command line

`sanctum` checks tools without opening the app. It runs the same scanner Sanctum runs when
a tool is added, and the same checks Sanctum applies before it installs a signed bundle. It
reads files only: it never opens Sanctum's database, never changes your library and never
uses the network.

It is meant for two jobs:

- **Publishers** run it in CI, so a release that would ask users for more access than the
  last one fails the build instead of surprising people on the approval screen.
- **Administrators** run it on a `.sanctum` file before handing it out, to see who signed
  it and what it will ask for.

## Install

The command is not in the release downloads yet. Build it from a checkout with Rust 1.88
or newer:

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

## Output and exit status

`--json` prints one JSON object. `scan` gives `file`, `checksum`, `name`, `bundle`,
`capabilities` (scanner shape), `summary` (plain language), and with `--declared` or
`--baseline` also `ok` and `undeclared`. `verify` gives `ok`, `app_id`, `name`, `version`,
`checksum`, `issued_at`, `signer`, `trust`, `declared`, `capabilities`, `summary`,
`undeclared` and `problems`, or `ok: false` with `error` when the signature does not hold.

| Status | Meaning |
|---|---|
| 0 | Every check passed |
| 1 | A check failed: undeclared or new capabilities, a bad signature, an untrusted signer |
| 2 | The command could not run: bad arguments, or a file that is missing, too large, not text or not a bundle |

## Not yet

Commands that work on an installed library (`add`, `list`, exporting a tool's data) need
Sanctum's database and come later. See issue #8.
