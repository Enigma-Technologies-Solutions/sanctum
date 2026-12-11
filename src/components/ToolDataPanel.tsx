// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { useCallback, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Commands } from "@/lib/commands";
import { exportMessage, importMessage } from "@/lib/toolData";
import type { ToolDataImportPreview } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { AlertTriangle, Download, Loader2, Upload } from "lucide-react";

interface ToolDataPanelProps {
  toolId: string;
  toolName: string;
}

const body = {
  fontFamily: "Inter, system-ui, sans-serif",
  fontSize: 13,
  color: "var(--app-ink-2)",
  margin: 0,
  lineHeight: 1.5,
} as const;

function when(iso: string): string {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
}

/**
 * Export a tool's saved data to a file, and import it back (issue #6). Only localStorage goes
 * in the file. The tool's window must be closed for either; Sanctum says so if it is not.
 */
export function ToolDataPanel({ toolId, toolName }: ToolDataPanelProps) {
  const [busy, setBusy] = useState<"export" | "check" | "import" | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<{ path: string; preview: ToolDataImportPreview } | null>(null);

  const reset = () => {
    setMessage(null);
    setError(null);
  };

  const handleExport = useCallback(async () => {
    reset();
    setPending(null);
    setBusy("export");
    try {
      setMessage(exportMessage(await Commands.exportToolData(toolId)));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }, [toolId]);

  const handleChoose = useCallback(async () => {
    reset();
    setPending(null);
    const selected = await open({
      title: "Choose a Sanctum tool data file",
      filters: [{ name: "Sanctum tool data", extensions: ["json"] }],
      multiple: false,
    });
    if (!selected) return;
    const path = Array.isArray(selected) ? selected[0] : selected;
    setBusy("check");
    try {
      setPending({ path, preview: await Commands.previewToolDataImport(toolId, path) });
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }, [toolId]);

  const handleImport = useCallback(async () => {
    if (!pending) return;
    reset();
    setBusy("import");
    try {
      const r = await Commands.importToolData(toolId, pending.path, pending.preview.fileSha256);
      setMessage(importMessage(r.entries));
      setPending(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }, [toolId, pending]);

  const p = pending?.preview;

  return (
    <div className="space-y-3">
      <p style={body}>
        Save what {toolName} keeps in its storage to a file, or replace it with a file you saved earlier. The
        file holds localStorage only, and it can hold secrets: keep it somewhere safe. Close the tool's window
        first.
      </p>
      <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
        <Button size="sm" variant="outline" className="gap-1.5" disabled={busy !== null} onClick={handleExport}>
          {busy === "export" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Download className="h-3.5 w-3.5" />}
          Export data…
        </Button>
        <Button size="sm" variant="outline" className="gap-1.5" disabled={busy !== null} onClick={handleChoose}>
          {busy === "check" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Upload className="h-3.5 w-3.5" />}
          Import data…
        </Button>
      </div>

      {p && pending && (
        <div
          role="alertdialog"
          aria-label="Import tool data"
          style={{
            background: "var(--app-surface)",
            border: "1px solid var(--app-border)",
            borderRadius: 8,
            padding: "10px 12px",
            display: "flex",
            flexDirection: "column",
            gap: 8,
          }}
        >
          <p style={body}>
            Replace everything {toolName} has saved with {p.entries === 1 ? "1 item" : `${p.entries} items`} from{" "}
            <strong>{p.name}</strong>, exported {when(p.exportedAt)}?
          </p>
          {!p.sameApp && (
            <p style={{ ...body, color: "var(--warn-ink)", display: "flex", gap: 6 }}>
              <AlertTriangle className="h-3.5 w-3.5 flex-shrink-0" style={{ marginTop: 3 }} aria-hidden="true" />
              Neither tool is signed, so nothing proves this file came from the same tool. Import it only if you
              exported it yourself from this tool.
            </p>
          )}
          {!p.sameVersion && (
            <p style={body}>It was exported from a different version of the tool. The tool may read it differently.</p>
          )}
          <div style={{ display: "flex", gap: 6 }}>
            <Button size="sm" variant="destructive" className="gap-1.5" disabled={busy !== null} onClick={handleImport}>
              {busy === "import" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Upload className="h-3.5 w-3.5" />}
              Replace its data
            </Button>
            <Button size="sm" variant="ghost" autoFocus disabled={busy !== null} onClick={() => setPending(null)}>
              Cancel
            </Button>
          </div>
        </div>
      )}

      {message && (
        <p role="status" style={{ ...body, color: "var(--ok-ink)" }}>
          {message}
        </p>
      )}
      {error && (
        <p role="alert" style={{ ...body, color: "var(--danger-ink)" }}>
          {error}
        </p>
      )}
    </div>
  );
}
