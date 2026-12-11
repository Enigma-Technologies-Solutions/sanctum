// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Commands } from "@/lib/commands";
import { resetToolDataSupported } from "@/lib/toolData";
import { DeleteToolConfirm } from "./DeleteToolConfirm";

vi.mock("@/lib/commands", () => ({
  Commands: { deleteTool: vi.fn(), toolDataSupported: vi.fn() },
}));

const C = vi.mocked(Commands);

function show(signed: boolean) {
  const onDeleted = vi.fn();
  const onCancel = vi.fn();
  render(
    <DeleteToolConfirm toolId="tool-1" toolName="Notes" signed={signed} onDeleted={onDeleted} onCancel={onCancel} />,
  );
  return { onDeleted, onCancel };
}

beforeEach(() => {
  vi.resetAllMocks();
  resetToolDataSupported();
  C.toolDataSupported.mockResolvedValue(true);
  C.deleteTool.mockResolvedValue(undefined);
});

describe("deleting a tool", () => {
  it("asks whether to keep the data, and keeps it when asked", async () => {
    const user = userEvent.setup();
    const { onDeleted } = show(true);
    await user.click(await screen.findByRole("button", { name: /Delete, keep data/ }));
    expect(C.deleteTool).toHaveBeenCalledWith("tool-1", false);
    expect(onDeleted).toHaveBeenCalledWith("tool-1");
  });

  it("erases the data when asked", async () => {
    const user = userEvent.setup();
    show(true);
    await user.click(await screen.findByRole("button", { name: /Delete with its data/ }));
    expect(C.deleteTool).toHaveBeenCalledWith("tool-1", true);
  });

  it("says a signed app gets its data back, and a tool from a file does not", async () => {
    const { unmount } = render(
      <DeleteToolConfirm toolId="t" toolName="Notes" signed onDeleted={vi.fn()} onCancel={vi.fn()} />,
    );
    expect(await screen.findByText(/same publisher, the data comes back/)).toBeInTheDocument();
    unmount();
    show(false);
    expect(await screen.findByText(/added again from a file starts empty/)).toBeInTheDocument();
  });

  it("shows why it failed and deletes nothing it was not told to", async () => {
    const user = userEvent.setup();
    C.deleteTool.mockRejectedValue("The tool was not deleted. Close the tool's window first, then try again.");
    const { onDeleted } = show(true);
    await user.click(await screen.findByRole("button", { name: /Delete with its data/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Close the tool's window first");
    expect(onDeleted).not.toHaveBeenCalled();
    // The choice is offered again.
    expect(screen.getByRole("button", { name: /Delete, keep data/ })).toBeEnabled();
  });

  it("on Windows asks only whether to delete, as before", async () => {
    const user = userEvent.setup();
    C.toolDataSupported.mockResolvedValue(false);
    show(true);
    const del = await screen.findByRole("button", { name: /^Delete$/ });
    expect(screen.queryByRole("button", { name: /keep data/ })).toBeNull();
    expect(screen.queryByText(/comes back/)).toBeNull();
    await user.click(del);
    expect(C.deleteTool).toHaveBeenCalledWith("tool-1", false);
  });

  it("can be cancelled", async () => {
    const user = userEvent.setup();
    const { onCancel } = show(false);
    await user.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalled();
    expect(C.deleteTool).not.toHaveBeenCalled();
  });
});
