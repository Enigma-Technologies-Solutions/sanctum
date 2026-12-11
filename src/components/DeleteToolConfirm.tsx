// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { useCallback, useState } from "react";
import { Commands } from "@/lib/commands";
import { useToolDataSupported } from "@/lib/toolData";
import { Button } from "@/components/ui/button";
import { Archive, Loader2, Trash2 } from "lucide-react";

interface DeleteToolConfirmProps {
  toolId: string;
  toolName: string;
  /** Installed from a signed bundle, so kept data can come back with the same app. */
  signed: boolean;
  onDeleted: (toolId: string) => void;
  onCancel: () => void;
  /** "card" for the library card, "bar" for the strip across Inspect. */
  layout?: "card" | "bar";
}

const text = (size: number) => ({
  fontFamily: "Inter, system-ui, sans-serif",
  fontSize: size,
  color: "var(--danger-ink)",
  margin: 0,
});

/**
 * Asks how to delete a tool: keep what it saved, or erase that too (issue #6). Where keeping
 * data is not offered (Windows), it asks only whether to delete, as before.
 */
export function DeleteToolConfirm({
  toolId,
  toolName,
  signed,
  onDeleted,
  onCancel,
  layout = "card",
}: DeleteToolConfirmProps) {
  const supported = useToolDataSupported();
  const [busy, setBusy] = useState<"keep" | "erase" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const size = layout === "bar" ? 13 : 12;
  const icon = layout === "bar" ? "h-3.5 w-3.5" : "h-3 w-3";

  const run = useCallback(
    async (deleteData: boolean) => {
      setBusy(deleteData ? "erase" : "keep");
      setError(null);
      try {
        await Commands.deleteTool(toolId, deleteData);
        onDeleted(toolId);
      } catch (e) {
        setError(String(e));
        setBusy(null);
      }
    },
    [toolId, onDeleted],
  );

  const keepNote = signed
    ? "If you keep its data and add this app again from the same publisher, the data comes back."
    : "If you keep its data, it stays on this computer, but a copy added again from a file starts empty. To move the data to a new copy, export it first from Inspect, Data.";

  return (
    <div
      role="alertdialog"
      aria-label={`Delete ${toolName}`}
      style={
        layout === "bar"
          ? {
              padding: "10px 20px",
              background: "rgba(210,64,46,.06)",
              borderBottom: "1px solid rgba(210,64,46,.15)",
              display: "flex",
              flexDirection: "column",
              gap: 8,
            }
          : {
              margin: "0 18px 14px",
              background: "rgba(210,64,46,.06)",
              border: "1px solid rgba(210,64,46,.2)",
              borderRadius: 8,
              padding: "10px 12px",
              display: "flex",
              flexDirection: "column",
              gap: 8,
            }
      }
    >
      <p style={text(size)}>
        Delete <strong>{toolName}</strong> and all its versions? This cannot be undone.
      </p>
      {supported && <p style={{ ...text(size - 1), color: "var(--app-ink-2)" }}>{keepNote}</p>}
      <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
        {supported ? (
          <>
            <Button size="sm" variant="outline" className="gap-1.5" disabled={busy !== null} onClick={() => run(false)}>
              {busy === "keep" ? <Loader2 className={`${icon} animate-spin`} /> : <Archive className={icon} />}
              Delete, keep data
            </Button>
            <Button size="sm" variant="destructive" className="gap-1.5" disabled={busy !== null} onClick={() => run(true)}>
              {busy === "erase" ? <Loader2 className={`${icon} animate-spin`} /> : <Trash2 className={icon} />}
              Delete with its data
            </Button>
          </>
        ) : (
          <Button size="sm" variant="destructive" className="gap-1.5" disabled={busy !== null} onClick={() => run(false)}>
            {busy ? <Loader2 className={`${icon} animate-spin`} /> : <Trash2 className={icon} />}
            Delete
          </Button>
        )}
        <Button size="sm" variant="ghost" autoFocus disabled={busy !== null} onClick={onCancel}>
          Cancel
        </Button>
      </div>
      {error && (
        <p role="alert" style={text(size - 1)}>
          {error}
        </p>
      )}
    </div>
  );
}
