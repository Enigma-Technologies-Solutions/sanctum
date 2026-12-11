// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { useEffect, useState } from "react";
import { Commands } from "@/lib/commands";
import type { ToolDataExport } from "@/lib/types";

let known: boolean | null = null;

/**
 * Whether keeping, exporting and importing a tool's data is offered here. False on Windows
 * (F5 in docs/security-review-threat-model.md), and while the answer is not in yet, so the
 * controls never flash up and vanish.
 */
export function useToolDataSupported(): boolean {
  const [ok, setOk] = useState(known ?? false);
  useEffect(() => {
    if (known !== null) return;
    let live = true;
    Promise.resolve()
      .then(() => Commands.toolDataSupported())
      .then((v) => {
        known = v === true;
        if (live) setOk(known);
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);
  return ok;
}

/** For tests: forget the cached answer. */
export function resetToolDataSupported() {
  known = null;
}

function items(n: number) {
  return n === 1 ? "1 item" : `${n} items`;
}

/** What to tell the person after an export. */
export function exportMessage(r: ToolDataExport): string {
  if (!r.saved) return "Not exported. No file was saved.";
  let msg = `Exported ${items(r.entries)} to ${r.path}.`;
  if (r.indexedDb && r.indexedDb > 0) {
    msg +=
      r.indexedDb === 1
        ? " The tool also keeps 1 IndexedDB database, which the file does not include."
        : ` The tool also keeps ${r.indexedDb} IndexedDB databases, which the file does not include.`;
  }
  return msg;
}

export function importMessage(n: number): string {
  return `Imported ${items(n)}. The tool's earlier data was replaced.`;
}
