import { describe, expect, it } from "vitest";
import { backendAvailable, ipc, isCommandError } from "./ipc";
import { translate } from "./strings";

describe("ipc on the mock platform", () => {
  it("is not connected to a backend in tests", () => {
    expect(backendAvailable()).toBe(false);
  });

  it("lists mock windows with the WindowInfo shape", async () => {
    const windows = await ipc.listWindows();
    expect(windows.length).toBeGreaterThan(0);
    expect(windows[0]).toEqual({
      id: expect.any(String),
      title: "Dark War Survival",
      processName: expect.any(String),
      clientSize: { width: expect.any(Number), height: expect.any(Number) },
    });
  });

  it("saves a mock test frame with the path and dimensions shape", async () => {
    const windows = await ipc.listWindows();
    const res = await ipc.saveTestFrame(windows[0].id);
    expect(res).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: windows[0].clientSize.width,
      height: windows[0].clientSize.height,
    });

    const err = await ipc.saveTestFrame("0xDEAD").then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(err) && err.code).toBe("invalid");
  });

  it("stitches and opens a mock capture output with the StitchSummary shape", async () => {
    const summary = await ipc.stitch("mock-20261204-120000_L1");
    expect(summary).toEqual({
      width: expect.any(Number),
      height: expect.any(Number),
      pyramidLevels: expect.any(Number),
    });

    await expect(
      ipc.openOutput("mock-20261204-120000_L1"),
    ).resolves.toBeUndefined();

    const badStitch = await ipc.stitch("../escape").then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(badStitch) && badStitch.code).toBe("invalid");

    const badOpen = await ipc.openOutput("").then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(badOpen) && badOpen.code).toBe("invalid");
  });

  it("rejects unbuilt commands with a not_implemented CommandError", async () => {
    const error = await ipc.stopCapture().then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(error) && error.code).toBe("not_implemented");
  });
});

describe("translate", () => {
  it("fills placeholders and keeps unknown ones", () => {
    expect(translate("en", "windowSize", { w: 1920, h: 1080 })).toBe(
      "1920 × 1080 px",
    );
    expect(translate("ar", "selected", {})).toBe("المختارة: {title}");
    expect(
      translate("ar", "savedTestFrame", {
        w: 1920,
        h: 1080,
        path: "output/debug/mock.bmp",
      }),
    ).toBe("تم حفظ إطار بحجم 1920 × 1080 بكسل في output/debug/mock.bmp");
  });
});
