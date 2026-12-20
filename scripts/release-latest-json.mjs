// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions
//
// Writes the updater's latest.json for a release from its signed files. Run by the last job of
// .github/workflows/release.yml, after every platform has uploaded; see scripts/lib/latest-json.mjs.
//
//   node scripts/release-latest-json.mjs --dir DIR --tag v0.7.0 --repo OWNER/NAME --notes FILE --out FILE
//
// DIR holds the release's .sig files (gh release download TAG -p '*.sig' -D DIR).

import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';
import { latestJson } from './lib/latest-json.mjs';

const { values: a } = parseArgs({
  options: { dir: { type: 'string' }, tag: { type: 'string' }, repo: { type: 'string' }, notes: { type: 'string' }, out: { type: 'string' } },
});
for (const k of ['dir', 'tag', 'repo', 'notes', 'out']) if (!a[k]) throw new Error(`--${k} is required`);
if (!/^v\d+\.\d+\.\d+$/.test(a.tag)) throw new Error(`--tag must look like v1.2.3, not ${a.tag}`);

const sigs = Object.fromEntries(
  readdirSync(a.dir).filter((f) => f.endsWith('.sig')).map((f) => [f.slice(0, -4), readFileSync(join(a.dir, f), 'utf8')]),
);
const json = latestJson({
  version: a.tag.slice(1),
  tag: a.tag,
  repo: a.repo,
  notes: readFileSync(a.notes, 'utf8').trim(),
  pubDate: new Date().toISOString(),
  sigs,
});
writeFileSync(a.out, JSON.stringify(json, null, 2) + '\n');
console.log(`${a.out}: ${json.version}, ${Object.keys(json.platforms).length} platforms`);
