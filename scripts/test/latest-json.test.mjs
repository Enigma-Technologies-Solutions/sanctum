// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { PLATFORM_KEYS, latestJson } from '../lib/latest-json.mjs';

const here = dirname(fileURLToPath(import.meta.url));
// The latest.json and the asset list of the published v0.6.0, after the repair (15 platforms).
const real = JSON.parse(readFileSync(join(here, 'fixtures/latest-0.6.0.json'), 'utf8'));
const assets = JSON.parse(readFileSync(join(here, 'fixtures/assets-0.6.0.json'), 'utf8'));
const repo = 'Enigma-Technologies-Solutions/sanctum';

/** The .sig files of v0.6.0: every asset with a .sig beside it, with the signature latest.json holds. */
function sigs060() {
  const byFile = Object.fromEntries(Object.values(real.platforms).map((p) => [p.url.split('/').pop(), p.signature]));
  const out = {};
  for (const a of assets.filter((n) => n.endsWith('.sig'))) {
    const file = a.slice(0, -4);
    assert.ok(byFile[file], `${a} is on the release but not in latest.json`);
    out[file] = byFile[file] + '\n';
  }
  return out;
}

const build = (sigs) => latestJson({ version: '0.6.0', tag: 'v0.6.0', repo, notes: real.notes, pubDate: real.pub_date, sigs });

test('rebuilds the published v0.6.0 latest.json from its signed files', () => {
  assert.deepEqual(build(sigs060()), real);
});

test('covers the same 15 platforms as 0.5.0 and 0.6.0', () => {
  assert.deepEqual(PLATFORM_KEYS, Object.keys(real.platforms).sort());
});

test('refuses a release with a platform missing', () => {
  const sigs = sigs060();
  delete sigs['Sanctum_universal.app.tar.gz'];
  assert.throws(() => build(sigs), /darwin-aarch64: expected one signed file/);
  const arm = sigs060();
  delete arm['Sanctum_0.6.0_arm64.deb'];
  assert.throws(() => build(arm), /linux-aarch64-deb/);
});

test('refuses two files for one platform, and a file of another version', () => {
  assert.throws(() => build({ ...sigs060(), 'Sanctum_0.5.0_amd64.deb': 'x' }), /linux-x86_64-deb: expected one signed file/);
  const old = sigs060();
  old['Sanctum_0.5.0_x64-setup.exe'] = old['Sanctum_0.6.0_x64-setup.exe'];
  delete old['Sanctum_0.6.0_x64-setup.exe'];
  assert.throws(() => build(old), /is not version 0\.6\.0/);
});
