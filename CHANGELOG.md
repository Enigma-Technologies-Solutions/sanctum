<!--
SPDX-License-Identifier: AGPL-3.0-only
Copyright (C) 2026 Enigma Technologies Solutions
-->

# Changelog

Notable changes to Sanctum. Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/);
versions follow [semantic versioning](https://semver.org/spec/v2.0.0.html).

`release.yml` links every GitHub Release body here, so each tag should leave a
section behind.

## [Unreleased]

### Added

- Organisation policy, schema 2 (issue #9, step 1 of docs/enterprise-trust.md).
  `allowed_sources` limits how tools may be added (`registry`, `bundle`, `html`), and
  `create: "off"` turns Create off whatever the user chose. Settings lists each rule in plain
  words and the file it came from. Schema 1 files keep working. See docs/policy.md.
- `sanctum add` refuses what the organisation policy refuses, with code `policy`.

### Changed

- The policy code moved into a crate, `sanctum-policy`, that the app and the command line
  share, with test vectors in `spec/policy/vectors.json`. A broken policy file now also stops
  tools being added and turns Create off, not only opening tools.

## [0.6.0] - 2026-12-17

### Added

- Every tool window, drafts included, has a read-only `window.sanctum.tool`: the checksum of
  the running file, the approvals the window enforces, and the signature Sanctum recorded
  (publisher key, name when anchored, trust, app id, version), or `null`. Set by Rust when the
  window opens, frozen, and it grants nothing. The Sanctum version is not exposed. See
  `docs/tool-info.md`. (#7)
- `sanctum add` installs a signed bundle into a library without opening the app, for
  provisioning, and `sanctum list` lists a library. `add` makes every check the app makes,
  in the same code: signature, declaration, downgrade, and the publisher pin. An update
  signed by another key is refused and both keys are named; `--replace-publisher NEWKEY`
  replaces the tool only when NEWKEY signed the file, and clears its approvals. An unknown
  signer needs `--allow-unanchored`. The library is `--library`, `SANCTUM_LIBRARY`, or the
  app's own folder. See `docs/cli.md`. (#8)
- The `sanctum` command line is in the release downloads: one archive per platform (macOS
  universal, Windows x64, Linux x86_64 and arm64), each with a `.sha256` file. On macOS it is
  signed and notarized like the app. (#8)

### Changed

- `window.sanctum` now exists in every tool window. A tool that used `window.sanctum` alone to
  detect smart card access must check `window.sanctum.smartcard` instead. (#7)
- The library code (database, storing versions, installing bundles, listing) moved from the
  app into a crate, `sanctum-library`, that the app and the command line share. The app
  behaves as before. The `sanctum` command line is now 0.2.0.

## [0.5.0] - 2026-12-13

### Added

- Delete now asks whether to keep what the tool saved. A signed app deleted with its data kept
  and added again from the same publisher key, from a file or a registry, gets its data back;
  signed by another key, it starts empty. Its approvals are not kept. Delete with its data
  erases the tool's `localStorage`, IndexedDB and caches first. (#6)
- Inspect has a Data tab to export a tool's `localStorage` to a file and import it again, after
  a preview. A signed app's data goes only into the same app, and a file can change only the
  tool's storage, never its approvals. IndexedDB is not exported; the export says when a tool
  has some. See `docs/tool-data.md`. (#6)
- These are on macOS and Linux only. On Windows, Delete works as before and the Data tab is not
  shown, until the tool address question (F5 in the threat model) is settled.

## [0.4.0] - 2026-12-05

### Added

- A `sanctum` command line with `scan` and `verify`. `scan` runs the app's capability scanner
  on an HTML file or bundle and can fail a CI build when a release asks for more than its
  declaration or the previous release. `verify` checks a `.sanctum` bundle the way Sanctum
  does before installing it. Build it with `cargo install --path src-tauri/crates/sanctum-cli`;
  see `docs/cli.md`. The scanner now lives in its own crate, `sanctum-scan`, shared by the
  app and the command line.

### Fixed

- Create could not run git, python3 or the other developer tools when the selected Xcode had
  another name, such as `/Applications/Xcode_16.2.app` or `Xcode-beta.app`. Sanctum's sandbox
  now also opens the developer folder that `xcode-select` or `DEVELOPER_DIR` names, after
  checking that it is a real developer folder and not a broad part of the disk.

### Security

- An update for an installed tool must now be signed by the same key as the installed version.
  Before, a `.sanctum` file for the same app with a higher version, signed by anyone, replaced
  the tool and could read what it had stored. A file signed by another key is now refused, and
  nothing changes. If you opened the file yourself, Sanctum shows both publishers and both keys
  and lets you replace the tool anyway: it keeps its stored data and starts with no approvals.
  A registry never replaces a tool's publisher.

## [0.3.1] - 2026-11-24

### Fixed

- Stop pressed in the Create window in the moment after Send could be lost, and Codex then
  kept working until it finished. Stop now names the message it is for, and Sanctum holds it
  until that message starts.

## [0.3.0] - 2026-11-23

### Added

- Build apps with Codex, an experiment that is **off by default**. Settings has a Turn on button.
  While it is off, Sanctum shows no Create controls, downloads nothing and starts nothing. When it
  is on, you sign in with ChatGPT, Sanctum downloads Codex to your computer, and you describe a
  tool in plain words. Your messages and the drafts Codex writes are sent to OpenAI. Tools made
  this way are marked "Made with Codex" and start with no approvals. Building apps is offered on
  macOS only for now; on Linux and Windows Settings says it is not available yet.
- Delete agent data, in Settings: signs out, stops Codex, removes everything Sanctum keeps for it
  (the Codex program, the sign-in, conversations and drafts) and turns building apps off. Apps
  already in your library stay.
- Settings shows Codex's licence (Apache-2.0), where it is downloaded from, and that it is checked
  against a hash built into Sanctum.
- Drafts keep a history in the Create window: preview an earlier draft or go back to it.
- Standing instructions apply to every app Codex builds.
- Modify with Codex, under Update for a tool Codex made, opens the Create window with that tool
  in a Sources sidebar.
- Tool windows can save files: from a page's own blob or data link they go to your Downloads
  folder with no prompt, never over an existing file, and programs and scripts are refused.
- Enigma PDF Watermark, a signed tool that marks PDFs for each recipient, in the Catalogue.
- Registry notices. A banner in the Tool Vault lists a newer version of a tool you installed, and a
  tool its registry withdrew. A registry built into Sanctum stops a withdrawn version from opening.
  A registry you pinned yourself only warns. Settings has a Check now button and an option to check
  once a day while Sanctum is open, which is **off by default**. Neither changes what a tool is
  approved to do.
- Enigma Hash Check, a signed tool that compares a file with the checksum its publisher gave you,
  in the Catalogue.

### Fixed

- Tools can read every code from a YubiKey's OATH (TOTP) applet in one request. CALCULATE ALL
  was refused because it shares an instruction byte with SELECT; it is now allowed while that
  applet is selected, and SELECT by name is still refused (#3).
- Long answers from the YubiKey OATH applet are read in full. Sanctum now continues them with
  the applet's SEND REMAINING instead of GET RESPONSE, which it rejects (#4).
- A smart card reader the system still lists but can no longer use (a key just unplugged) no
  longer turns the whole reader list into an error; it is left out and the other readers work.

### Security

- On macOS, Codex runs inside a sandbox of Sanctum's own, around Codex's own sandbox. Commands it
  runs can read only system folders and the app being built, write only to that app's folder,
  reach no network and start no program outside the sandbox. Codex itself can reach only
  `chatgpt.com` and `auth.openai.com`, through a proxy inside Sanctum. Details in
  `docs/security-review-0.3.0.md`.
- The sign-in page Sanctum opens for Codex must be on `auth.openai.com`.
- Sanctum's own commands now run only in the windows granted them. Before, nothing in the
  permission files kept a tool window away from them; an encryption step of the isolation
  pattern did. Tool windows are granted none, and a test fails if a command is added without
  being declared.
- A tool cannot open a new window. On Windows such a window would have had none of the tool's
  limits.
- A tool approved for a smart card can no longer send commands addressed to the reader itself
  (class `FF`), which on some readers could reach an applet the tool was not approved for.
- One tool's long smart card exchange no longer holds up other tools' card calls.
- Tool windows also refuse to save AppleScript, macro-enabled Office files and Windows shell
  formats such as `.library-ms` and `.settingcontent-ms`, nor macOS configuration profiles,
  Shortcuts, Finder location files and plug-in bundles.
- `rustls-webpki` and `webpki-root-certs` updated for RUSTSEC-2026-0382 and RUSTSEC-2026-0383.
- The app no longer contacts Google Fonts when it starts. Its fonts are bundled.
  Review: `docs/security-review-threat-model.md`.

## [0.2.0] - 2026-10-19

### Added

- First run: an empty Tool Vault now shows a welcome panel with one obvious step, "Browse
  signed tools". It adds the Enigma registry (one request, only when clicked) and opens the
  Catalogue. Nothing is installed by it.
- New brand mark: the "st" monogram replaces the nested squares in the app icon, the header, the
  favicons and every social card. `scripts/gen-brand.mjs` draws the icons, social cards and
  per-tool previews. The website has a Signed tools section and an Install in Sanctum button on
  each tool page, a blog (`blog-src/`, built by `scripts/build-blog.mjs`) and a feed.
- `sanctum://install?app=<app_id>` links open Sanctum on a confirmation for that tool. Nothing
  is downloaded, added or installed until you click, and an install gives the tool no access.
  Each tool page on the website has an Install in Sanctum button, and `workers/install/` is a
  Cloudflare Worker for an `https://enigmahq.sh/install/<app_id>` version that works where
  custom links are blocked. Format and rules: `docs/deep-link.md`.
- Settings has an Appearance section: System (default), Light or Dark for the Sanctum
  window. Tools you open keep their own look. The choice is a display preference kept in the
  window's local storage.
- Signed example bundles are downloadable from `sanctum.enigma.sh/apps/`, with a page per
  tool showing its changelog and manual. They are published as a signed registry under
  `sanctum.enigma.sh/registry/v1/` (format in `docs/registry-format.md`).
  `scripts/build-registry.mjs` builds it from `registry/` and refuses any bundle not signed
  through the Enigma root; `scripts/sign-registry.sh` signs it with a separate registry key
  certified for registry ids only; `scripts/verify-registry.mjs` checks the result.
  `sanctum-bundle registry-sign` signs registry files. Example tools now have monogram
  icons, made by `scripts/gen-example-icon.mjs`. `scripts/resign-examples.sh <version>`
  rebuilds and signs both tools.
- The registry format v1: JSON Schemas, a reference verifier and signed test vectors in
  `spec/registry/`, and a Rust verifier (`sanctum_bundle::registry`) that gives the same
  verdict on every vector.
- Registry client commands (`list_registries`, `add_registry`, `refresh_registry`,
  `remove_registry`). A registry is added by address, over HTTPS only, and must be signed by a
  key compiled into Sanctum or one you pin. Its verified catalogue is cached and checked again
  on use. A failed refresh changes nothing. Requests happen only when you add or refresh, and
  carry no identifiers. You can now install from a registry's catalogue
  (`registry_catalogue`, `install_from_registry`, `install_all_from_registry`): the bundle is
  checked against the signed index, verified like any bundle, and must match what the index
  said before anything is written. Withdrawn versions are refused. Installing, updating or
  installing everything approves nothing.
- A **Catalogue** tab: add the Enigma registry in one click (or another registry by address,
  pinning its signing key only after you have seen it), browse tools with what each one asks
  for shown before installing, open a tool's changelog, manual and screenshots (each checked
  against the registry's signed hashes), install one or all, refresh, and remove. Manuals are
  shown as formatted text from a strict Markdown subset; links are copied, never followed.
- Signed tool bundles (`.sanctum`). A bundle carries an HTML tool and an Ed25519 signature
  over its hash, name, version and declared capabilities. Sanctum checks the signature and
  the file hash before anything is written, refuses a file that uses capabilities the
  publisher did not declare, and refuses to move an app to an older version. Installing a
  bundle approves nothing: the tool starts with no permissions like any other.
- The tool's Inspect view shows the publisher for bundle installs. The Enigma root key is
  compiled in, so a publisher certified by it shows as verified; any other signer shows as
  unknown.
- `sanctum-bundle` command line tool (`src-tauri/crates/sanctum-bundle`) to create keys,
  issue publisher certificates, and sign and inspect bundles, and `scripts/sign-tool.sh`.
- Organisation policy, first control: `pinned_checksums`. An administrator places a
  read-only `policy.json` in a system path and only listed tool versions open. A policy file
  that cannot be trusted blocks tools instead of being ignored. See `docs/policy.md`.
- Library cards show a small publisher badge for tools installed from a signed bundle. Hover
  or focus it for "Verified publisher: <name>" (or "Unknown publisher") and what a signature
  does and does not mean.
- Redesigned tool cards: Run and Inspect as a joined pair, Update and Delete in a "more" menu,
  calmer capability chips and more room between sections.
- Settings screen with About, how Sanctum works, update check, organisation policy status and
  the publisher keys this build recognises. The top bar shows the real version instead of
  "v0" and no longer says "Offline", because the update check contacts GitHub.
- New desktop app icon based on the website mark (concentric volt squares), drawn separately
  for large and small sizes. Sources and a build script are in `src-tauri/icons/source/`.
- Shamir Secret Sharing example (`examples/shamir/`): split a secret into shares and rebuild
  it from any chosen number of them, in one HTML file that asks Sanctum for no permissions.
  A new default share format carries the needed number, a set id and checksums, so a wrong,
  mistyped or mixed-up share is reported instead of silently producing garbage. A plain
  format stays compatible with the shamir-secret-sharing package and the original ssss-made-easy
  site. Tests: `node --test examples/shamir/test/*.test.mjs`. Rebuild the page with
  `node examples/shamir/build.mjs`; CI fails if `index.html` is out of date.
- `docs/registry.md`: design for the trusted registry and private registries.

### Fixed

- The update banner no longer repeats "update check failed".
- Tool icons given as a data URI containing single quotes (most inline SVGs) were cut off at
  the first quote and showed as a broken image. Icons are now read with their own quote
  character, refreshed when a version is added, and a card falls back to the initials tile if
  an icon still fails to load.

### Security

- A confirmation from a `sanctum://` link cannot be clicked in its first moments on screen, so
  a page that opens links in a loop cannot swap the dialog under your click.
- Text from a registry (names, descriptions, manuals, changelogs) is shown without direction
  overrides, zero-width or control characters, so a pinned registry cannot make one name look
  like another. Review: `docs/security-review-0.2.0.md`.
- `rustls` is updated to 0.23.46, which fixes four advisories in the TLS stack that registry
  downloads use.

## [0.1.0] - 2026-09-21

First release. macOS builds are signed with a Developer ID certificate
(`Enigma Technologies Solutions Limited`, team `477TM7R48U`), notarized by Apple
and stapled, so they open with only the standard downloaded-from-the-Internet
prompt. Windows installers are not yet code-signed; SmartScreen will ask for
*More info → Run anyway*. Linux packages are unsigned, as is usual for
`.deb`/`.AppImage`. Every update payload on every platform is minisign-signed
and verified before install.

### Added: smart card access for tools

Sanctum can hand an approved tool a raw APDU channel to **one** smart card
applet, over the platform PC/SC stack (WinSCard, pcsc-lite or macOS PCSC, all
shipped with the OS). This is the first working implementation of the
`device_broker.rs` seam.

The motivating case is CTAP2 `hmac-secret`: a FIDO2 card will compute
`HMAC-SHA256(CredRandom, salt)` inside the chip, where `CredRandom` never
leaves it. WebAuthn doesn't expose that to web pages, so a browser-based tool can't
use it.

- `smartcard.rs`: the broker, with reader enumeration, sessions, AID allow-list,
  APDU policy, ISO 7816 response chaining.
- `window.sanctum.smartcard` in approved tool windows:
  `listReaders`, `open`, `select`, `transmit`, `close`.
- `DetectedCapability::Smartcard` with per-applet approval; the static scan
  lifts literal AIDs out of tool source so the prompt can name the applet
  ("FIDO2 / WebAuthn (CTAP)") instead of asking for blanket card access.
- Rust tests: 55 → 95.

**No Tauri IPC was re-enabled for tool windows.** The bridge is same-origin
`fetch` to `sanctum-tool://tool-{id}/__sanctum/v1/…`, answered by the custom
protocol handler, where the caller's identity is the webview label supplied by
the runtime rather than anything the page can set. Re-enabling IPC would have
handed tools a general-purpose `invoke` and made the whole surface depend on
the ACL never regressing.

Enforcement, all in Rust:

| Guard | Effect |
|-------|--------|
| Capability check | No approval → no readers, no sessions, no APDUs |
| AID allow-list | `select` refused unless that exact AID was approved |
| No re-selection | Raw `transmit` refuses interindustry `SELECT` / `MANAGE CHANNEL` / `GET RESPONSE`, so a tool approved for FIDO cannot pivot to PIV or OpenPGP on the same card |
| Select-before-transmit | Raw APDUs refused until an approved applet is selected |
| Session ownership | Sessions bound to the opening tool, dropped when its window closes |

CSP change is one directive: approved tools get `connect-src 'self'
sanctum-tool:`, their own origin, served entirely by Sanctum, with no path off
the machine. The scheme is named explicitly because WebKitGTK does not reliably
match a custom-scheme document against `'self'`.

### Fixed

- **Reader enumeration no longer resets cards.** Dropping a `pcsc::Card`
  disconnects with `Disposition::ResetCard`; listing readers was therefore
  power-cycling every card it looked at, which on a contactless card means
  deactivating it until the user re-presents it. Every disconnect is now an
  explicit `LeaveCard`.
- **Card presence is read with `SCardGetStatusChange`,** not by connect-probing.
  Connecting succeeds against cards the driver has already lost and cannot
  distinguish present-and-working from present-but-`MUTE`.
- **A card reset mid-session recovers in place.** Sanctum reconnects, re-selects the
  applet and retries once. Only a physically absent card surfaces to the tool
  (HTTP 409).
- **WebKitGTK renders correctly on Raspberry Pi.** The DMABUF renderer paints
  torn horizontal bands on the Pi's V3D driver; `WEBKIT_DISABLE_DMABUF_RENDERER`
  is now set on Linux before GTK initialises, unless the environment already
  sets it.

### Changed: bundle identifier

- **Bundle identifier is now `sh.enigma.sanctum`** (was `app.sanctum.dev`, a
  domain ETS never owned). Changed before the first signed release on purpose:
  the identifier is baked into the code-signing identity and the app-data path
  (`~/Library/Application Support/sh.enigma.sanctum/` on macOS), so changing it
  after release would strand every user's `sanctum.db`. Development installs
  keep their data at the old path; move the directory across to carry it over.

### Changed: build and CI

- **CI builds no longer attempt to sign.** With an updater public key in
  `tauri.conf.json` and no private key in the environment, `tauri build`
  refuses to run, which had been failing every platform. CI now builds with
  `createUpdaterArtifacts` off; signing stays in `release.yml`.
- **macOS CI is one universal leg, not two per-arch legs.** GitHub retired the
  `macos-13` Intel image, so the x86_64 job was never assigned a runner. It
  queued for 24 hours until the run was cancelled, holding the matrix red while
  every other leg passed. Intel coverage now comes from cross-compiling on the
  M-series runner, matching what `release.yml` already ships. The unsigned
  `.dmg` is uploaded as an artifact.
- **`release.yml` no longer fails macOS when no signing certificate exists.**
  The bundler codesigns on the *presence* of `APPLE_CERTIFICATE`; passing the
  secret through unconditionally set it to the empty string and every macOS
  build died importing an empty `.p12`. The Apple variables are now exported
  only when the certificate secret is non-empty, so the leg builds unsigned
  until the Developer ID certificate is enrolled.
- **Linux arm64 is in both matrices,** on `ubuntu-22.04-arm`. It is
  22.04 on purpose, whose glibc (2.35) predates Raspberry Pi OS Bookworm's (2.36), so the
  `.deb` installs there. A 24.04 build does not.
- Linux jobs upload their `.deb` and `.AppImage` as workflow artifacts.
- `scripts/pi-setup.sh` and `scripts/pi-build.sh` build on a Pi directly.
- The build step runs under `bash` on every platform; PowerShell strips the
  quotes out of inline JSON arguments.
- The `.deb` declares `pcscd`, `libpcsclite1` and `libccid`.

### Security

- Updater signing key rotated to minisign ID `59F59E13694FB434`. The previous
  key's public half had been left in `tauri.conf.json` after rotation, a
  pairing that signs successfully and is then rejected by every client. Verify
  `~/.tauri/*.key.pub` against the config `pubkey` after any rotation; the
  failure is silent by construction.

### Verified on hardware

A Cryptknox FIDO2 card, driven from an HTML tool inside Sanctum on a Raspberry
Pi 400 (Alcor Link AK9567, contact slot):

- applet select, `getInfo` (`FIDO_2_1`, `hmac-secret`, no PIN set),
  `makeCredential`, `clientPIN(getKeyAgreement)`, `getAssertion` with the
  `hmac-secret` extension, all returning `9000`;
- the derived secret is **stable** across repeated derivations with the same
  passphrase, **different** for a different passphrase, and **survives an
  application restart**, because the bytes come from the card, not from anything the
  page retained.

Contactless readers brown the card out during key generation and leave it mute
until re-presented; a contact reader does not.

[Unreleased]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.3.1...v0.4.0
[0.3.1]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Enigma-Technologies-Solutions/sanctum/releases/tag/v0.1.0
