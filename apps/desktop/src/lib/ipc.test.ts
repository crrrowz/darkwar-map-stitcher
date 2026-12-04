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
      title: "DarkWar",
      processName: "DarkWar.exe",
      clientSize: { width: 900, height: 979 },
    });
  });

  it("saves a mock test frame with the path and dimensions shape", async () => {
    const windows = await ipc.listWindows();
    const res = await ipc.saveTestFrame(windows[0].id);
    expect(res).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: windows[0].clientSize.width,
      height: windows[0].clientSize.height,
      waitedMs: null,
    });

    const err = await ipc.saveTestFrame("0xDEAD").then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(err) && err.code).toBe("invalid");
  });

  it("saves and loads mock calibration by window title and level", async () => {
    const windows = await ipc.listWindows();
    const crop = {
      origin: { x: 60, y: 80 },
      size: { width: 760, height: 800 },
    };
    await ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L2",
      crop,
    });
    const loaded = await ipc.loadCalibration(windows[0].title, "L2");
    expect(loaded).toEqual({
      clientSize: windows[0].clientSize,
      level: "L2",
      crop,
    });
    expect(await ipc.loadCalibration(windows[0].title, "L1")).toBeNull();

    const cropped = await ipc.saveTestFrame(windows[0].id);
    expect(cropped).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: crop.size.width,
      height: crop.size.height,
      waitedMs: 100,
    });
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
