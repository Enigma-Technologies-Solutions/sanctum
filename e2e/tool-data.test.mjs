// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

// A tool's saved data (issue #6, docs/tool-data.md), through the real WebView: the hidden window
// on the tool's origin, Sanctum's page in it, and the chunked bridge. Export ends in the system
// save dialog, which these tests cannot drive, so it is a manual check; import and erase use the
// same window and page.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { App, BINARY } from './driver.mjs';

// Signed apps are made per test with throwaway keys. They install unanchored ("an unknown
// publisher"), which is enough: keeping data is pinned to the key, not to a certificate.
const BUNDLER = join(dirname(BINARY), 'sanctum-bundle');

async function withApp(body) {
  const app = await App.launch({});
  try {
    await body(app);
  } catch (e) {
    e.message += `\n--- Sanctum's output ---\n${app.log.join('').slice(-3000)}`;
    throw e;
  } finally {
    await app.quit();
  }
}

/** Runs a Sanctum command from the main window. Errors come back as `{ error }`. */
function call(app, cmd, args = {}) {
  return app.eval(
    'main',
    `try { return { ok: await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)}) }; }
     catch (e) { return { error: String(e) }; }`,
  );
}

const PAGE = '<!doctype html><title>Data Test</title><script>localStorage.setItem("seen", "1")</script>';

test('import writes through the hidden window, then delete with its data erases it', async () => {
  await withApp(async (app) => {
    // Off on Windows (F5); these tests run on macOS, where it must be on.
    assert.equal((await call(app, 'tool_data_supported')).ok, process.platform !== 'win32');
    if (process.platform === 'win32') return;

    const added = await call(app, 'ingest_html', { html: PAGE, sourceFilename: 'data-test.html' });
    assert.ok(added.ok, added.error);
    const tool = added.ok.tool;

    // Three items, one big enough to need two chunks each way.
    const file = join(app.work, 'data.json');
    const entries = [
      { key: 'a', value: '1' },
      { key: 'ü', value: 'é😀' },
      { key: 'big', value: 'x'.repeat(40 * 1024) },
    ];
    writeFileSync(
      file,
      JSON.stringify({
        format: 'sanctum-tool-data/1',
        app_id: null,
        name: 'Data Test',
        checksum: tool.current_ver,
        exported_at: '2026-12-08T10:00:00Z',
        entries,
      }),
    );

    const preview = await call(app, 'preview_tool_data_import', { toolId: tool.id, path: file });
    assert.ok(preview.ok, preview.error);
    assert.equal(preview.ok.entries, 3);
    assert.equal(preview.ok.sameApp, false);
    assert.equal(preview.ok.sameVersion, true);

    const imported = await call(app, 'import_tool_data', {
      toolId: tool.id,
      path: file,
      fileSha256: preview.ok.fileSha256,
    });
    assert.ok(imported.ok, imported.error);
    assert.equal(imported.ok.entries, 3);
    // The hidden window is gone once the job ends.
    assert.ok(!(await app.windows()).includes(`tool-${tool.id}`));

    // A file changed after the preview is refused.
    writeFileSync(file, JSON.stringify({ format: 'sanctum-tool-data/1' }));
    const swapped = await call(app, 'import_tool_data', {
      toolId: tool.id,
      path: file,
      fileSha256: preview.ok.fileSha256,
    });
    assert.match(swapped.error ?? '', /changed after you chose it/);

    // Erasing runs the same window; if it failed, the tool would not be deleted.
    const gone = await call(app, 'delete_tool', { toolId: tool.id, deleteData: true });
    assert.ok(!gone.error, gone.error);
    assert.deepEqual((await call(app, 'list_tools')).ok, []);
    assert.ok(!(await app.windows()).includes(`tool-${tool.id}`));
  });
});


// ── Keep, re-add, export, import (the checks once done by hand in `pnpm tauri dev`) ──────────
//
// The test cannot read a tool's storage from its window (tool windows have no IPC), so it reads
// it the way Sanctum does: an export through the hidden window. Under the suite, export skips
// the save dialog and writes into the test's folder (`e2e::save_path`).

function bundler(...args) {
  if (!existsSync(BUNDLER)) {
    execFileSync('cargo', ['build', '-q', '-p', 'sanctum-bundle'], {
      cwd: join(dirname(BINARY), '../..'),
      stdio: 'inherit',
    });
  }
  return execFileSync(BUNDLER, args, { encoding: 'utf8' });
}

/** A fresh signing key in `dir`. */
function keygen(dir, name) {
  const key = join(dir, `${name}.key`);
  bundler('keygen', '--out', key);
  return key;
}

/** A `.sanctum` file for `appId`, signed by `key`. Same app id and version: same HTML. */
function signedApp(dir, key, appId, { version = '1.0.0', out = `${appId}-${version}.sanctum` } = {}) {
  const html = join(dir, `${appId}.html`);
  writeFileSync(
    html,
    `<!doctype html><title>${appId}</title><script>localStorage.setItem("seen", "1")</script>`,
  );
  const declared = join(dir, 'declared.json');
  writeFileSync(declared, JSON.stringify(['storage']));
  const file = join(dir, out);
  bundler('sign', '--key', key, '--html', html, '--app-id', appId, '--name', appId,
    '--version', version, '--declared', declared, '--out', file);
  return file;
}

async function install(app, file) {
  const r = await call(app, 'ingest_bundle_from_path', { path: file });
  assert.ok(r.ok, JSON.stringify(r.error));
  return r.ok;
}

async function tools(app) {
  const r = await call(app, 'list_tools');
  assert.ok(r.ok, r.error);
  return r.ok;
}

/** Writes an import file for `tool` and imports it, through the preview, as the Data tab does. */
async function seed(app, tool, appId, entries) {
  const file = join(app.work, `seed-${tool.id}.json`);
  writeFileSync(
    file,
    JSON.stringify({
      format: 'sanctum-tool-data/1',
      app_id: appId,
      name: tool.name,
      checksum: tool.current_ver,
      exported_at: '2026-12-11T10:00:00Z',
      entries,
    }),
  );
  return importFile(app, tool, file);
}

async function importFile(app, tool, file) {
  const preview = await call(app, 'preview_tool_data_import', { toolId: tool.id, path: file });
  assert.ok(preview.ok, preview.error);
  const imported = await call(app, 'import_tool_data', {
    toolId: tool.id,
    path: file,
    fileSha256: preview.ok.fileSha256,
  });
  assert.ok(imported.ok, imported.error);
  return { preview: preview.ok, imported: imported.ok };
}

/** The tool's `localStorage`, as an export file sees it. */
async function exportData(app, toolId) {
  const r = await call(app, 'export_tool_data', { toolId });
  assert.ok(r.ok, r.error);
  assert.equal(r.ok.saved, true);
  assert.ok(r.ok.path.startsWith(app.work), `export went to ${r.ok.path}`);
  const file = JSON.parse(readFileSync(r.ok.path, 'utf8'));
  assert.equal(file.entries.length, r.ok.entries);
  return { result: r.ok, file };
}

const sorted = (entries) => [...entries].sort((a, b) => a.key.localeCompare(b.key));

/** Values unique to this run, so storage left by an earlier run can never pass a check. */
const run = `${process.pid}-${Date.now()}`;
const ENTRIES = [
  { key: 'note', value: `kept ${run}` },
  { key: 'ü', value: `é😀 ${run}` },
];

test('delete keeping data, re-add from the same key: data comes back, approvals do not', async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    const key = keygen(app.work, 'publisher');
    const bundle = signedApp(app.work, key, 'sh.e2e.keep');

    const first = await install(app, bundle);
    const tool = first.tool;
    await seed(app, tool, 'sh.e2e.keep', ENTRIES);
    const approved = await call(app, 'update_approvals', { toolId: tool.id, approved: ['storage'] });
    assert.ok(approved.ok, approved.error);
    assert.deepEqual((await tools(app))[0].tool.approvals, ['storage']);

    const gone = await call(app, 'delete_tool', { toolId: tool.id, deleteData: false });
    assert.ok(!gone.error, gone.error);
    assert.deepEqual(await tools(app), []);

    const again = await install(app, bundle);
    assert.equal(again.tool.id, tool.id, 'the same id, so the same origin and storage');
    assert.ok(again.warnings.some((w) => /saved before it was deleted is back/.test(w)), again.warnings.join(' | '));
    assert.deepEqual((await tools(app))[0].tool.approvals, [], 'approvals are not kept');

    const { file } = await exportData(app, again.tool.id);
    assert.deepEqual(sorted(file.entries), sorted(ENTRIES));
    assert.equal(file.app_id, 'sh.e2e.keep');
  });
});

test('delete keeping data, re-add signed by another key: it starts empty and says why', async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    const original = signedApp(app.work, keygen(app.work, 'original'), 'sh.e2e.rekey');
    const tool = (await install(app, original)).tool;
    await seed(app, tool, 'sh.e2e.rekey', ENTRIES);
    assert.ok(!(await call(app, 'delete_tool', { toolId: tool.id, deleteData: false })).error);

    const impostor = signedApp(app.work, keygen(app.work, 'impostor'), 'sh.e2e.rekey', {
      out: 'impostor.sanctum',
    });
    const other = await install(app, impostor);
    assert.notEqual(other.tool.id, tool.id, 'a new id, so a new origin');
    assert.ok(other.warnings.some((w) => /signed by a different key/.test(w)), other.warnings.join(' | '));
    assert.deepEqual((await exportData(app, other.tool.id)).file.entries, []);
  });
});

test('delete with its data: re-adding the same app starts empty', async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    const bundle = signedApp(app.work, keygen(app.work, 'publisher'), 'sh.e2e.erase');
    const tool = (await install(app, bundle)).tool;
    await seed(app, tool, 'sh.e2e.erase', ENTRIES);
    assert.ok(!(await call(app, 'delete_tool', { toolId: tool.id, deleteData: true })).error);

    const again = await install(app, bundle);
    assert.notEqual(again.tool.id, tool.id, 'nothing was kept for this app');
    assert.ok(!again.warnings.some((w) => /back/.test(w)), again.warnings.join(' | '));
    assert.deepEqual((await exportData(app, again.tool.id)).file.entries, []);
  });
});

test('export, then import into a fresh library', async () => {
  if (process.platform === 'win32') return;
  // Keys and bundles outlive the first app's folder: the second launch wipes the library.
  const keep = execFileSync('mktemp', ['-d'], { encoding: 'utf8' }).trim();
  const bundle = signedApp(keep, keygen(keep, 'publisher'), 'sh.e2e.move');
  const moved = join(keep, 'moved.json');

  await withApp(async (app) => {
    const tool = (await install(app, bundle)).tool;
    await seed(app, tool, 'sh.e2e.move', ENTRIES);
    const { result, file } = await exportData(app, tool.id);
    assert.equal(result.entries, ENTRIES.length);
    assert.equal(result.indexedDb ?? 0, 0);
    assert.equal(statSync(result.path).mode & 0o777, 0o600, 'the file can hold secrets');
    assert.equal(file.format, 'sanctum-tool-data/1');
    assert.equal(file.checksum, tool.current_ver);
    writeFileSync(moved, readFileSync(result.path));
  });

  await withApp(async (app) => {
    assert.deepEqual(await tools(app), [], 'a fresh library');
    const tool = (await install(app, bundle)).tool;
    const { preview, imported } = await importFile(app, tool, moved);
    assert.equal(preview.sameApp, true);
    assert.equal(preview.sameVersion, true);
    assert.equal(imported.entries, ENTRIES.length);
    assert.deepEqual(sorted((await exportData(app, tool.id)).file.entries), sorted(ENTRIES));
  });
});

test("a tool cannot take another tool's data, and an import never touches approvals", async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    const key = keygen(app.work, 'publisher');
    const a = (await install(app, signedApp(app.work, key, 'sh.e2e.a'))).tool;
    const b = (await install(app, signedApp(app.work, key, 'sh.e2e.b'))).tool;
    const plain = await call(app, 'ingest_html', { html: PAGE, sourceFilename: 'plain.html' });
    assert.ok(plain.ok, plain.error);
    const unsigned = plain.ok.tool;

    await seed(app, a, 'sh.e2e.a', ENTRIES);
    const fromA = (await exportData(app, a.id)).result.path;
    await seed(app, unsigned, null, [{ key: 'u', value: run }]);
    const fromUnsigned = (await exportData(app, unsigned.id)).result.path;

    assert.ok((await call(app, 'update_approvals', { toolId: b.id, approved: ['storage'] })).ok);
    const before = await tools(app);

    // A signed app's data goes only into the same app, even from the same publisher.
    const intoB = await call(app, 'preview_tool_data_import', { toolId: b.id, path: fromA });
    assert.ok(intoB.error, 'A’s data previewed into B');
    const intoUnsigned = await call(app, 'preview_tool_data_import', { toolId: unsigned.id, path: fromA });
    assert.ok(intoUnsigned.error, 'A’s data previewed into an unsigned tool');
    // And an unsigned tool's data never goes into a signed app.
    const unsignedIntoA = await call(app, 'preview_tool_data_import', { toolId: a.id, path: fromUnsigned });
    assert.ok(unsignedIntoA.error, 'unsigned data previewed into a signed app');
    // Import is refused at the write too, not only at the preview.
    const forced = await call(app, 'import_tool_data', {
      toolId: b.id,
      path: fromA,
      fileSha256: 'x'.repeat(64),
    });
    assert.ok(forced.error);

    // A file that tries to carry approvals is refused outright.
    const sneaky = join(app.work, 'sneaky.json');
    const parsed = JSON.parse(readFileSync(fromA, 'utf8'));
    writeFileSync(sneaky, JSON.stringify({ ...parsed, approvals: ['network'] }));
    const sneak = await call(app, 'preview_tool_data_import', { toolId: a.id, path: sneaky });
    assert.ok(sneak.error, 'a file with an approvals field was accepted');

    // A good import changes storage only.
    await importFile(app, a, fromA);
    const after = await tools(app);
    const approvals = (list) => Object.fromEntries(list.map((t) => [t.tool.id, t.tool.approvals]));
    assert.deepEqual(approvals(after), approvals(before));
    assert.deepEqual((await exportData(app, b.id)).file.entries, [], 'B still has nothing');
  });
});

test('a tool that saved nothing exports an empty file', async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    const tool = (await install(app, signedApp(app.work, keygen(app.work, 'p'), 'sh.e2e.empty'))).tool;
    const { result, file } = await exportData(app, tool.id);
    assert.equal(result.entries, 0);
    assert.deepEqual(file.entries, []);
  });
});
