<!--
SPDX-License-Identifier: AGPL-3.0-only
Copyright (C) 2026 Enigma Technologies Solutions
-->

# A tool's saved data

Issue #6. A tool keeps what it saves in the WebView's storage for its own origin,
`sanctum-tool://tool-{id}/`. Sanctum adds three things on top of that: keeping the data when a
tool is deleted, exporting it to a file, and importing it from one.

**macOS and Linux only for now.** On Windows, wry serves a tool from another form of address,
and whether each tool there has an origin of its own is not confirmed yet (F5 in
[security-review-threat-model.md](security-review-threat-model.md)). Kept data handed back to an
id would make a shared origin matter more, so on Windows Delete works as it always has and the
Data tab is not shown. `tool_data::SUPPORTED` is the switch.

## Delete

Delete asks which of two things you want.

- **Delete, keep data.** The tool's files, versions and approvals go. Its data stays where the
  WebView keeps it. For a signed app, Sanctum records the app id, the tool id and the publisher
  key (table `kept_tool_data`). When the same app is added again, from a `.sanctum` file or a
  registry, and it is signed by the same key, it gets its old id back, so its old origin, so its
  old data. It does not get its old approvals back. Signed by another key, it starts empty and
  Sanctum says why: an app id is only a name, and anyone can put it in a statement.
  A tool added from a file has nothing to match a later copy by, so its data stays on disk but
  no new copy can reach it. Export it first to move it.
- **Delete with its data.** Sanctum erases `localStorage`, every IndexedDB database and the
  Cache API for the tool's origin first, then deletes the tool. If erasing fails, nothing is
  deleted.

## Export and import

In Inspect, the Data tab has **Export data…** and **Import data…**. The tool's window must be
closed for either.

The file holds `localStorage` only. IndexedDB values are structured clones (blobs, dates, typed
arrays, keys of several types) and do not go into JSON without loss, so they are not exported.
When the tool has IndexedDB databases, the export says how many the file leaves out.

```json
{
  "format": "sanctum-tool-data/1",
  "app_id": "sh.enigma.otp-vault",
  "name": "OTP Vault",
  "checksum": "<sha-256 of the version current at export>",
  "exported_at": "2026-12-08T10:00:00Z",
  "entries": [{ "key": "otp:vault", "value": "…" }]
}
```

`app_id` is `null` for a tool added from a file. The file is written `0600` on macOS and Linux,
through a temporary file beside it. It can hold secrets.

Import replaces the tool's `localStorage` with the file's entries, after a preview:

- Data from a signed app goes only into the same app id. Data from an unsigned tool goes only
  into an unsigned tool, and the preview says nothing proves the two are the same tool.
- A file from another version of the tool is allowed, with a note.
- The import reads the file again and refuses it if its SHA-256 is not the one previewed.
- If the WebView's quota stops the write halfway, the page puts back what was there.
- Only storage changes. The file has no place for approvals or capabilities, and a file with
  any field the format does not name is refused.

Limits: 16 MB file, 12 MB of keys and values, 100,000 entries, 30 seconds per job.

## How it works

Sanctum cannot read WKWebView, WebView2 or WebKitGTK storage files: each engine owns a private,
version-specific format. So it asks the WebView. For an export, import or erase, Sanctum opens a
hidden window with the tool's label, which gives it the tool's origin and storage. While that
job runs, the protocol handler answers that window with Sanctum's own page and nothing else:
not the tool's files, not the smart card bridge. The page has a CSP with one nonce script and
`connect-src 'self'`, and talks to Rust through `__sanctum/v1/data/{put,get,done}` with that
nonce, in 24 KB chunks over GET. The window has no IPC, no popups, no downloads, and navigation
confined to the origin. `open_tool_window` refuses while a job runs, and a job refuses while
the tool's window is open, so the tool's code never shares the origin with the page.

Code: `src-tauri/src/tool_data.rs` (format, checks, bridge, page),
`src-tauri/src/commands/tool_data.rs` (commands, file I/O), `delete_tool_inner` in
`commands/library.rs`, `take_kept_tool` in `commands/bundle.rs`, `open_data_window` in
`commands/runner.rs`. Interface: `src/components/DeleteToolConfirm.tsx`,
`src/components/ToolDataPanel.tsx`.

## Tests

`cargo test` covers the file format and every refusal, the bridge (nonce, order, size, one job
per tool, only Sanctum's page while a job runs), the keep and reuse rules against a real
database, and private, whole writes. `pnpm test` covers both Delete choices, the Windows
fallback, and export and import with their previews and errors. `e2e/tool-data.test.mjs` runs
the real app: an import (two chunks) and an erase through the hidden window; delete keeping the
data and re-adding a signed app from the same key (data back, approvals not) and from another
key (empty); export, then import into a fresh library; and the refusals between tools. Under the
suite, export writes into the test's folder instead of opening the save dialog
(`e2e::save_path`), so only the dialog itself stays a manual check.
