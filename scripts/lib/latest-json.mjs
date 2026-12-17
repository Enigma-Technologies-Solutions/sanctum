// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions
//
// Builds the updater's latest.json from the signed files on a GitHub release.
//
// tauri-action can write latest.json itself, but each platform job then downloads it, adds its
// own entries and uploads it again. Two jobs that finish together overwrite each other, and
// 0.6.0 went out without macOS and Linux arm64 that way. So the jobs upload only their files
// and .sig files, and one job after them writes latest.json with this (scripts/release-latest-json.mjs).
//
// Every platform below must be found exactly once, or this throws: a release must not be
// published with a platform silently missing.

/** Updater platform keys and the file each one points at, as tauri-action names them. */
const RULES = [
  { keys: ['darwin-aarch64', 'darwin-aarch64-app', 'darwin-x86_64', 'darwin-x86_64-app'], match: /^Sanctum_universal\.app\.tar\.gz$/ },
  { keys: ['linux-aarch64', 'linux-aarch64-appimage'], match: /^Sanctum_[^_]+_aarch64\.AppImage$/ },
  { keys: ['linux-aarch64-deb'], match: /^Sanctum_[^_]+_arm64\.deb$/ },
  { keys: ['linux-aarch64-rpm'], match: /^Sanctum-[^-]+-\d+\.aarch64\.rpm$/ },
  { keys: ['linux-x86_64', 'linux-x86_64-appimage'], match: /^Sanctum_[^_]+_amd64\.AppImage$/ },
  { keys: ['linux-x86_64-deb'], match: /^Sanctum_[^_]+_amd64\.deb$/ },
  { keys: ['linux-x86_64-rpm'], match: /^Sanctum-[^-]+-\d+\.x86_64\.rpm$/ },
  { keys: ['windows-x86_64', 'windows-x86_64-msi'], match: /^Sanctum_[^_]+_x64_en-US\.msi$/ },
  { keys: ['windows-x86_64-nsis'], match: /^Sanctum_[^_]+_x64-setup\.exe$/ },
];

/**
 * @param {object} o
 * @param {string} o.version   e.g. "0.7.0"
 * @param {string} o.tag       e.g. "v0.7.0"
 * @param {string} o.repo      e.g. "Enigma-Technologies-Solutions/sanctum"
 * @param {string} o.notes     the release body
 * @param {string} o.pubDate   ISO 8601
 * @param {Record<string, string>} o.sigs  file name (without .sig) to the contents of its .sig
 */
export function latestJson({ version, tag, repo, notes, pubDate, sigs }) {
  const platforms = {};
  for (const { keys, match } of RULES) {
    const files = Object.keys(sigs).filter((f) => match.test(f));
    if (files.length !== 1) {
      throw new Error(`${keys[0]}: expected one signed file matching ${match}, found ${files.length ? files.join(', ') : 'none'}`);
    }
    const [file] = files;
    // The macOS updater archive is the only file whose name carries no version.
    if (!file.startsWith('Sanctum_universal') && !file.includes(version)) {
      throw new Error(`${file} is not version ${version}`);
    }
    for (const key of keys) {
      platforms[key] = { signature: sigs[file].trim(), url: `https://github.com/${repo}/releases/download/${tag}/${file}` };
    }
  }
  const sorted = Object.fromEntries(Object.entries(platforms).sort(([a], [b]) => a.localeCompare(b)));
  return { version, notes, pub_date: pubDate, platforms: sorted };
}

export const PLATFORM_KEYS = RULES.flatMap((r) => r.keys).sort();
