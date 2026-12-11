// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { open } from "@tauri-apps/plugin-dialog";
import { Commands } from "@/lib/commands";
import { exportMessage } from "@/lib/toolData";
import { ToolDataPanel } from "./ToolDataPanel";

vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("@/lib/commands", () => ({
  Commands: { exportToolData: vi.fn(), previewToolDataImport: vi.fn(), importToolData: vi.fn() },
}));

const C = vi.mocked(Commands);
const pick = vi.mocked(open);

const preview = (over: object = {}) => ({
  name: "Notes",
  appId: "sh.enigma.notes",
  exportedAt: "2026-12-01T10:00:00Z",
  entries: 3,
  sameApp: true,
  sameVersion: true,
  fileSha256: "ab".repeat(32),
  ...over,
});

beforeEach(() => {
  vi.resetAllMocks();
});

function show() {
  render(<ToolDataPanel toolId="tool-1" toolName="Notes" />);
}

describe("exporting a tool's data", () => {
  it("reports what was saved, and what the file leaves out", async () => {
    const user = userEvent.setup();
    C.exportToolData.mockResolvedValue({ saved: true, path: "/tmp/Notes-data.json", entries: 2, indexedDb: 1 });
    show();
    await user.click(screen.getByRole("button", { name: /Export data/ }));
    expect(C.exportToolData).toHaveBeenCalledWith("tool-1");
    const status = await screen.findByRole("status");
    expect(status).toHaveTextContent("Exported 2 items to /tmp/Notes-data.json.");
    expect(status).toHaveTextContent("1 IndexedDB database, which the file does not include");
  });

  it("says so when the save dialog was closed", () => {
    expect(exportMessage({ saved: false, path: null, entries: 4, indexedDb: 0 })).toMatch(/No file was saved/);
    expect(exportMessage({ saved: true, path: "/x.json", entries: 1, indexedDb: null })).toBe("Exported 1 item to /x.json.");
  });

  it("shows the error, for example while the tool's window is open", async () => {
    const user = userEvent.setup();
    C.exportToolData.mockRejectedValue("Close the tool's window first, then try again.");
    show();
    await user.click(screen.getByRole("button", { name: /Export data/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Close the tool's window first");
  });
});

describe("importing a tool's data", () => {
  it("previews the file, then imports exactly the file it previewed", async () => {
    const user = userEvent.setup();
    pick.mockResolvedValue("/tmp/Notes-data.json");
    C.previewToolDataImport.mockResolvedValue(preview());
    C.importToolData.mockResolvedValue({ entries: 3 });
    show();
    await user.click(screen.getByRole("button", { name: /Import data/ }));
    const dialog = await screen.findByRole("alertdialog", { name: "Import tool data" });
    expect(dialog).toHaveTextContent("Replace everything Notes has saved with 3 items");
    expect(C.importToolData).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: /Replace its data/ }));
    expect(C.importToolData).toHaveBeenCalledWith("tool-1", "/tmp/Notes-data.json", "ab".repeat(32));
    expect(await screen.findByRole("status")).toHaveTextContent("Imported 3 items");
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("warns when nothing proves the file is from the same tool, or from another version", async () => {
    const user = userEvent.setup();
    pick.mockResolvedValue("/tmp/x.json");
    C.previewToolDataImport.mockResolvedValue(preview({ appId: null, sameApp: false, sameVersion: false }));
    show();
    await user.click(screen.getByRole("button", { name: /Import data/ }));
    const dialog = await screen.findByRole("alertdialog");
    expect(dialog).toHaveTextContent("nothing proves this file came from the same tool");
    expect(dialog).toHaveTextContent("different version");
  });

  it("refuses a file for another app without offering to import it", async () => {
    const user = userEvent.setup();
    pick.mockResolvedValue("/tmp/other.json");
    C.previewToolDataImport.mockRejectedValue("This file holds data for the app sh.enigma.otp-vault.");
    show();
    await user.click(screen.getByRole("button", { name: /Import data/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("sh.enigma.otp-vault");
    expect(screen.queryByRole("button", { name: /Replace its data/ })).toBeNull();
  });

  it("does nothing when no file is chosen, and can be cancelled", async () => {
    const user = userEvent.setup();
    pick.mockResolvedValue(null);
    show();
    await user.click(screen.getByRole("button", { name: /Import data/ }));
    expect(C.previewToolDataImport).not.toHaveBeenCalled();

    pick.mockResolvedValue("/tmp/Notes-data.json");
    C.previewToolDataImport.mockResolvedValue(preview());
    await user.click(screen.getByRole("button", { name: /Import data/ }));
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(C.importToolData).not.toHaveBeenCalled();
  });
});
