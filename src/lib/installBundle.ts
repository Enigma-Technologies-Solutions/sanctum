// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { ask } from "@tauri-apps/plugin-dialog";
import { Commands } from "./commands";
import type { BundleInstall, BundleInstallError, PublisherChange } from "./types";

function isInstallError(e: unknown): e is BundleInstallError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}

function who(name: string | null): string {
  return name ?? "an unknown publisher";
}

/** The question shown when an update is signed by a different key than the installed tool. */
export function publisherChangeQuestion(c: PublisherChange): string {
  return [
    `${c.toolName} was installed from ${who(c.installedPublisher)}.`,
    `This file is signed by ${who(c.newPublisher)}.`,
    "",
    `Installed key: ${c.installedKey}`,
    `This file's key: ${c.newKey}`,
    "",
    "An update normally comes from the same publisher. Replace the tool only if you know why the publisher changed.",
    "",
    "If you replace it, the new version can read everything this tool has stored, and it starts with no approvals.",
  ].join("\n");
}

/**
 * Install a .sanctum file the user chose. If it updates a tool from a different publisher,
 * ask before replacing it. Rejects with a message string, as the callers expect.
 */
export async function installBundle(path: string): Promise<BundleInstall> {
  try {
    return await Commands.ingestBundleFromPath(path);
  } catch (e) {
    if (!isInstallError(e)) throw String(e);
    const change = e.publisherChange;
    if (e.code !== "publisher_changed" || !change) throw e.message;
    const replace = await ask(publisherChangeQuestion(change), {
      title: "Different publisher",
      kind: "warning",
      okLabel: "Replace tool",
      cancelLabel: "Keep current",
    });
    if (!replace) {
      throw `Not updated: ${change.toolName} still comes from ${who(change.installedPublisher)}.`;
    }
    try {
      return await Commands.ingestBundleFromPath(path, true);
    } catch (again) {
      throw isInstallError(again) ? again.message : String(again);
    }
  }
}
