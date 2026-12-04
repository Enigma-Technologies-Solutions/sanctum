// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Enigma Technologies Solutions

import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.fn();
const ask = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invoke(...a) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: (...a: unknown[]) => ask(...a) }));

import { installBundle, publisherChangeQuestion } from "./installBundle";
import type { BundleInstallError, PublisherChange } from "./types";

const change: PublisherChange = {
  appId: "sh.enigma.otp-vault",
  toolName: "OTP Vault",
  installedKey: "ed25519:OLD",
  installedPublisher: "Enigma Technologies Solutions",
  newKey: "ed25519:NEW",
  newPublisher: null,
};
const refusal: BundleInstallError = {
  code: "publisher_changed",
  message: "Refusing to update OTP Vault",
  publisherChange: change,
};
const installed = { tool: { id: "t1" }, warnings: [] };

beforeEach(() => {
  invoke.mockReset();
  ask.mockReset();
});

describe("installBundle", () => {
  it("installs without asking when nothing is wrong", async () => {
    invoke.mockResolvedValueOnce(installed);
    await expect(installBundle("/x.sanctum")).resolves.toBe(installed);
    expect(invoke).toHaveBeenCalledWith("ingest_bundle_from_path", { path: "/x.sanctum", replacePublisher: false });
    expect(ask).not.toHaveBeenCalled();
  });

  it("passes an ordinary refusal through as its message", async () => {
    invoke.mockRejectedValueOnce({ code: "refused", message: "Refusing to install: altered.", publisherChange: null });
    await expect(installBundle("/x.sanctum")).rejects.toBe("Refusing to install: altered.");
    expect(ask).not.toHaveBeenCalled();
  });

  it("asks before replacing a publisher and changes nothing if the user keeps the current one", async () => {
    invoke.mockRejectedValueOnce(refusal);
    ask.mockResolvedValueOnce(false);
    await expect(installBundle("/x.sanctum")).rejects.toMatch(/Not updated: OTP Vault still comes from Enigma/);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(ask.mock.calls[0][1]).toMatchObject({ okLabel: "Replace tool", cancelLabel: "Keep current", kind: "warning" });
  });

  it("retries with replacePublisher only after the user agrees", async () => {
    invoke.mockRejectedValueOnce(refusal).mockResolvedValueOnce(installed);
    ask.mockResolvedValueOnce(true);
    await expect(installBundle("/x.sanctum")).resolves.toBe(installed);
    expect(invoke).toHaveBeenLastCalledWith("ingest_bundle_from_path", { path: "/x.sanctum", replacePublisher: true });
  });
});

describe("publisherChangeQuestion", () => {
  it("names both publishers and both keys, and says what replacing means", () => {
    const q = publisherChangeQuestion(change);
    expect(q).toContain("installed from Enigma Technologies Solutions");
    expect(q).toContain("signed by an unknown publisher");
    expect(q).toContain("ed25519:OLD");
    expect(q).toContain("ed25519:NEW");
    expect(q).toContain("can read everything this tool has stored");
    expect(q).toContain("no approvals");
    expect(q).not.toMatch(/[–—]/);
  });
});
