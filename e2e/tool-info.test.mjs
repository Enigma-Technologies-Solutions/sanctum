// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

// sanctum.tool (issue #7, docs/tool-info.md), read from a real tool window. Tool windows have no
// IPC, so the page writes what it sees to its own localStorage, the test closes the window, and
// reads the storage back with a data export (macOS and Linux, like tool-data.test.mjs).

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { App, BINARY } from './driver.mjs';

const BUNDLER = join(dirname(BINARY), 'sanctum-bundle');

// What the page records. Every check runs inside the page; the test compares the result.
const PROBE = `<!doctype html><title>Info Test</title><script>
  const s = window.sanctum;
  const t = s && s.tool;
  let replaced = false;
  try { window.sanctum = { tool: { checksum: 'forged' } }; } catch (_) {}
  try { t.checksum = 'forged'; } catch (_) {}
  try { t.approved.push('camera'); } catch (_) {}
  try { delete window.sanctum; } catch (_) {}
  replaced = window.sanctum !== s || t.checksum === 'forged' || t.approved.includes('camera');
  localStorage.setItem('probe', JSON.stringify({
    tool: t,
    keys: s ? Object.keys(s).sort() : null,
    frozen: !!t && Object.isFrozen(t) && Object.isFrozen(t.approved)
      && (t.signed === null || Object.isFrozen(t.signed)),
    replaced: replaced,
  }));
</script>`;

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

function call(app, cmd, args = {}) {
  return app.eval(
    'main',
    `try { return { ok: await window.__TAURI_INTERNALS__.invoke(${JSON.stringify(cmd)}, ${JSON.stringify(args)}) }; }
     catch (e) { return { error: String(e) }; }`,
  );
}

/** Opens the tool, lets the page run, closes it, and returns what the page recorded. */
async function probe(app, toolId) {
  const label = `tool-${toolId}`;
  const opened = await call(app, 'open_tool_window', { toolId });
  assert.ok(!opened.error, opened.error);
  await app.waitForWindow(label);
  let found = null;
  for (let i = 0; i < 20 && !found; i++) {
    await new Promise((r) => setTimeout(r, 500));
    if (i < 2) continue; // let the page load before closing it
    await app.close(label);
    await app.waitForWindow(label, { gone: true });
    const r = await call(app, 'export_tool_data', { toolId });
    assert.ok(r.ok, r.error);
    const file = JSON.parse(readFileSync(r.ok.path, 'utf8'));
    const entry = file.entries.find((e) => e.key === 'probe');
    if (entry) found = JSON.parse(entry.value);
    else {
      const again = await call(app, 'open_tool_window', { toolId });
      assert.ok(!again.error, again.error);
      await app.waitForWindow(label);
    }
  }
  assert.ok(found, 'the page never recorded sanctum.tool');
  return found;
}

test('an unsigned tool sees its checksum and approvals, frozen, and no signature', async () => {
  if (process.platform === 'win32') return; // export is off on Windows (F5)
  await withApp(async (app) => {
    const added = await call(app, 'ingest_html', { html: PROBE, sourceFilename: 'info-test.html' });
    assert.ok(added.ok, added.error);
    const tool = added.ok.tool;
    const approved = ['storage', { net: ['api.example.com'] }];
    const set = await call(app, 'update_approvals', { toolId: tool.id, approved });
    assert.ok(set.ok, set.error);

    const seen = await probe(app, tool.id);
    assert.deepEqual(seen.tool, {
      checksum: `sha256:${tool.current_ver}`,
      approved,
      signed: null,
    });
    // No card grant: sanctum.tool only, no bridge.
    assert.deepEqual(seen.keys, ['tool']);
    assert.equal(seen.frozen, true);
    assert.equal(seen.replaced, false, 'the page could change window.sanctum');
  });
});

test('a signed tool sees its signer, app id and version', async () => {
  if (process.platform === 'win32') return;
  await withApp(async (app) => {
    if (!existsSync(BUNDLER)) {
      execFileSync('cargo', ['build', '-q', '-p', 'sanctum-bundle'], {
        cwd: join(dirname(BINARY), '../..'),
        stdio: 'inherit',
      });
    }
    const key = join(app.work, 'k.key');
    execFileSync(BUNDLER, ['keygen', '--out', key]);
    const html = join(app.work, 'probe.html');
    writeFileSync(html, PROBE);
    const declared = join(app.work, 'declared.json');
    writeFileSync(declared, JSON.stringify(['storage']));
    const file = join(app.work, 'probe.sanctum');
    execFileSync(BUNDLER, ['sign', '--key', key, '--html', html, '--app-id', 'io.example.info',
      '--name', 'Info Test', '--version', '2.3.4', '--declared', declared, '--out', file]);
    const r = await call(app, 'ingest_bundle_from_path', { path: file });
    assert.ok(r.ok, JSON.stringify(r.error));
    const tool = r.ok.tool;

    const seen = await probe(app, tool.id);
    assert.equal(seen.tool.checksum, `sha256:${tool.current_ver}`);
    // A throwaway key is valid but anchored to nothing: never named.
    assert.deepEqual(seen.tool.signed, {
      publisher: r.ok.provenance.publisherKey,
      name: null,
      trust: 'unknown_signer',
      app: 'io.example.info',
      version: '2.3.4',
    });
    assert.ok(seen.tool.signed.publisher.startsWith('ed25519:'));
    assert.equal(seen.frozen, true);
  });
});
