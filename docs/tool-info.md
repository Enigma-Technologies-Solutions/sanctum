<!--
SPDX-License-Identifier: AGPL-3.0-only
Copyright (C) 2026 Enigma Technologies Solutions
-->

# `sanctum.tool`: what Sanctum recorded about the running tool

Issue #7. Every tool window, drafts included, has a read-only `window.sanctum.tool`. It tells
the tool what Sanctum checked and approved for it, so the tool can show the user which build is
running, or explain why a feature is off instead of failing on a CSP error. It grants nothing.

## API

```js
sanctum.tool.checksum   // "sha256:3a4b…": the bytes Sanctum just hashed and is serving
sanctum.tool.approved   // what this window enforces, in the manifest's shape:
                        // ["storage", {"net": ["api.example.com"]}, {"smartcard": ["a0000006472f0001"]}]
sanctum.tool.signed     // null, or:
                        // { publisher: "ed25519:…",                key that signed this version
                        //   name: "Example Ltd" | null,           only when the key is anchored
                        //   trust: "verified" | "unknown_signer",
                        //   app: "io.example.app",                signed app id
                        //   version: "1.2.0" }                    publisher's version string
sanctum.smartcard       // only with a smart card grant (README, "Smart card access")
```

- **Detection.** `window.sanctum` exists in every Sanctum tool window. Check
  `sanctum.smartcard` for the card bridge, not `window.sanctum`.
- **`approved`.** The approvals snapshot this window was opened with, which is also what its
  CSP was built from. A change in Inspect shows up the next time the window opens. A network
  approval may contain `(dynamic)`, which grants no host.
- **`signed`.** `null` for a page that was pasted, opened from a file, written by an agent, or
  is a draft. `trust` is `verified` when the key is a trust anchor or certified by one, and
  `unknown_signer` when the signature is valid but nothing vouches for the key; `name` is then
  `null`.
- **Drafts.** `checksum` is the hash of the draft's private copy, `approved` is `[]` and `signed`
  is `null`.
- **Frozen.** Every object is frozen and `window.sanctum` is non-writable and non-configurable.
  Not included: the Sanctum version, the tool id (it is already in `location.host`), paths,
  registries, other tools.

```js
const info = window.sanctum && window.sanctum.tool;
if (info) {
  footer.textContent = info.signed
    ? `${info.signed.app} ${info.signed.version}, signed by ${info.signed.name ?? 'an unknown publisher'}`
    : `Unsigned build ${info.checksum.slice(7, 19)}`;
  const net = info.approved.find((c) => c && c.net);
  if (!net) syncButton.title = 'Sync is off: network access was not approved for this tool.';
}
```

## How it gets there

`open_tool_window` (`src-tauri/src/commands/runner.rs`) already has every value. After the
integrity check it reads the provenance row for the verified hash, then
`tool_info::sanctum_global_script` builds one initialization script that runs after
`BLOCK_TAURI_IPC` and before the page is parsed. The values go in as one JSON string literal
passed to `JSON.parse`. With a card grant the same script also defines `sanctum.smartcard`,
which is why there is a single `window.sanctum`. The hidden data window (docs/tool-data.md)
serves Sanctum's own page and gets no `window.sanctum`.

## Threat model

1. **It grants nothing.** No request, no IPC, no CSP change. Without a card grant the script
   names no endpoint and calls no `fetch`, and the policy is the same with or without it.
2. **It tells the tool only about itself.** A tool can hash its own file and already knows its
   origin. What is new to it is its approvals and its signer. Nothing about other tools, the
   user, the host or the file system.
3. **It is not proof to anyone.** It runs in the page's own JavaScript. Any page can draw
   "verified", in Sanctum or in a browser that defines its own `window.sanctum`. The window
   title Sanctum sets stays the only thing the user can trust. A server must not trust values a
   tool sends it.
4. **What a networked tool can send out.** Its checksum, approvals and publisher key: its own
   facts, which it could already work out. The Sanctum version is left out, so a tool with
   network access cannot aim at bugs in a known build.
5. **Fixed at launch.** It matches the window's CSP. Approvals changed while the window is open
   appear the next time it opens, as the policy does.
6. **Database values cannot run as code.** Approvals and names go through serde into a single
   JSON string literal handed to `JSON.parse` (U+2028/2029 escaped too). A crafted value stays
   inside the string; a test feeds one that tries to close the literal.

## Tests

- `src-tauri/src/tool_info.rs`: the exact shape, `null` for unsigned, no name for an unanchored
  key, drafts, a crafted value staying data, no request without a card grant, the bridge being
  the only addition with one, no Sanctum version.
- `src-tauri/src/commands/runner.rs`: `sanctum.tool` is built from the verified hash and the
  CSP's approvals before the window is built; drafts get a draft's; the data window gets none.
- `e2e/tool-info.test.mjs`: reads `window.sanctum` from a real tool window and checks it is
  frozen and matches the library.
