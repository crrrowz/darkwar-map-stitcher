import { afterEach, describe, expect, it, vi } from "vitest";
import { resetMockState } from "../platform/mock";
import {
  backendAvailable,
  ipc,
  isCommandError,
  onMapReady,
  onRecordingFinished,
  onRecordingProgress,
  onRunFinished,
  onRunProgress,
  onSurveyFinished,
  onSurveyPreview,
  onSurveyProgress,
  type MapReady,
  type RecordingFinished,
  type RunFinished,
  type RecordingProgress,
  type SurveyFinished,
  type SurveyPreview,
  type SurveyProgress,
} from "./ipc";
import { translate } from "./strings";

afterEach(() => {
  vi.useRealTimers();
  resetMockState();
});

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
    const cropL1 = {
      origin: { x: 20, y: 30 },
      size: { width: 840, height: 880 },
    };
    const cropL2 = {
      origin: { x: 60, y: 80 },
      size: { width: 760, height: 800 },
    };

    // Only L2 calibrated: L2 returns L2 crop; L1 returns full client (no fallback).
    await ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L2",
      crop: cropL2,
    });
    const loaded = await ipc.loadCalibration(windows[0].title, "L2");
    expect(loaded).toEqual({
      clientSize: windows[0].clientSize,
      level: "L2",
      crop: cropL2,
    });
    expect(await ipc.loadCalibration(windows[0].title, "L1")).toBeNull();

    const fullWhenL1Uncalibrated = await ipc.saveTestFrame(windows[0].id, "L1");
    expect(fullWhenL1Uncalibrated).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: windows[0].clientSize.width,
      height: windows[0].clientSize.height,
      waitedMs: null,
    });

    // Now calibrate L1 too: L1 picked -> L1 crop; L2 picked -> L2 crop; level remembered.
    await ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L1",
      crop: cropL1,
    });
    const l1Shot = await ipc.saveTestFrame(windows[0].id, "L1");
    expect(l1Shot).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: cropL1.size.width,
      height: cropL1.size.height,
      waitedMs: 100,
    });
    expect((await ipc.getSettings(windows[0].title)).testFrameLevel).toBe("L1");

    const l2Shot = await ipc.saveTestFrame(windows[0].id, "L2");
    expect(l2Shot).toEqual({
      path: expect.stringMatching(/\.bmp$/),
      width: cropL2.size.width,
      height: cropL2.size.height,
      waitedMs: 100,
    });
    expect((await ipc.getSettings(windows[0].title)).testFrameLevel).toBe("L2");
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

  it("streams mock recording events and stops on stopRecording", async () => {
    const windows = await ipc.listWindows();
    vi.useFakeTimers();
    // Wait for mock invoke delay under fake timers isn't needed if we advance timers:
    const progressEvents: RecordingProgress[] = [];
    const finishedEvents: RecordingFinished[] = [];
    const offProg = onRecordingProgress((p) => progressEvents.push(p));
    const offDone = onRecordingFinished((d) => finishedEvents.push(d));

    const calPromise = ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L2",
      crop: { origin: { x: 60, y: 80 }, size: { width: 760, height: 800 } },
    });
    await vi.advanceTimersByTimeAsync(350);
    await calPromise;

    // Starting on uncalibrated L1 rejects.
    const uncalErrPromise = ipc.startRecording(windows[0].id, "L1").then(
      () => null,
      (e: unknown) => e,
    );
    await vi.advanceTimersByTimeAsync(350);
    const uncalErr = await uncalErrPromise;
    expect(isCommandError(uncalErr) && uncalErr.code).toBe("invalid");

    const startPromise = ipc.startRecording(windows[0].id, "L2");
    await vi.advanceTimersByTimeAsync(350);
    const started = await startPromise;
    expect(started.folder).toContain("_L2");

    await vi.advanceTimersByTimeAsync(550);
    expect(progressEvents.length).toBeGreaterThanOrEqual(2);
    expect(progressEvents[progressEvents.length - 1]).toEqual({
      kind: "recording-progress",
      frames: progressEvents.length,
      folder: started.folder,
    });

    const stopPromise = ipc.stopRecording();
    await vi.advanceTimersByTimeAsync(350);
    await stopPromise;

    expect(finishedEvents).toHaveLength(1);
    expect(finishedEvents[0]).toEqual({
      kind: "recording-finished",
      frames: progressEvents.length,
      folder: started.folder,
      reason: "stopped",
    });

    offProg();
    offDone();
  });

  it("a Run reports progress, finishes and hands over the map folder", async () => {
    vi.useFakeTimers();
    const windows = await (async () => {
      const p = ipc.listWindows();
      await vi.advanceTimersByTimeAsync(350);
      return p;
    })();
    const finished: RunFinished[] = [];
    const ready: MapReady[] = [];
    let progress = 0;
    const offs = [
      onRunProgress(() => {
        progress += 1;
      }),
      onRunFinished((e) => finished.push(e)),
      onMapReady((e) => ready.push(e)),
    ];
    const start = ipc.startCapture(windows[0].id, "L1");
    await vi.advanceTimersByTimeAsync(350);
    const captureId = await start;
    await vi.advanceTimersByTimeAsync(250 * 20);
    expect(progress).toBeGreaterThan(5);
    expect(finished).toEqual([
      expect.objectContaining({ reason: "edgeReached", complete: true }),
    ]);
    expect(ready[0]).toMatchObject({ captureId, error: null });
    for (const off of offs) off();
  });

  it("fits and loads mock perspective per level and clientSize", async () => {
    const windows = await ipc.listWindows();
    expect(await ipc.loadPerspective("L2", windows[0].clientSize)).toBeNull();

    await ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L2",
      crop: { origin: { x: 60, y: 80 }, size: { width: 760, height: 800 } },
    });

    const saved = await ipc.fitPerspective(
      "recordings/mock-20261204-120000_L2",
      "L2",
    );
    expect(saved).toEqual({
      level: "L2",
      clientSize: windows[0].clientSize,
      cropSize: { width: 760, height: 800 },
      perspective: expect.objectContaining({
        tiltY: expect.any(Number),
      }),
      measuredAt: expect.any(String),
      recordingFolder: "recordings/mock-20261204-120000_L2",
      rmsAfterPx: expect.any(Number),
      maxAfterPx: expect.any(Number),
    });

    const loaded = await ipc.loadPerspective("L2", windows[0].clientSize);
    expect(loaded).toEqual(saved);
    expect(await ipc.loadPerspective("L1", windows[0].clientSize)).toBeNull();
    expect(
      await ipc.loadPerspective("L2", { width: 800, height: 900 }),
    ).toBeNull();

    const badFolder = await ipc.fitPerspective("../escape", "L2").then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(badFolder) && badFolder.code).toBe("invalid");
  });

  it("streams mock survey preview, progress, finished events and updates getSurvey", async () => {
    const windows = await ipc.listWindows();
    vi.useFakeTimers();

    const previews: SurveyPreview[] = [];
    const progress: SurveyProgress[] = [];
    const finished: SurveyFinished[] = [];
    const offPrev = onSurveyPreview((p) => previews.push(p));
    const offProg = onSurveyProgress((p) => progress.push(p));
    const offDone = onSurveyFinished((d) => finished.push(d));

    const calP = ipc.saveCalibration({
      windowId: windows[0].id,
      level: "L1",
      crop: { origin: { x: 20, y: 40 }, size: { width: 820, height: 840 } },
    });
    await vi.advanceTimersByTimeAsync(350);
    await calP;

    const prevStart = ipc.startSurveyPreview(windows[0].id, "L1");
    await vi.advanceTimersByTimeAsync(350);
    await prevStart;
    await vi.advanceTimersByTimeAsync(450);
    expect(previews.length).toBeGreaterThanOrEqual(2);
    expect(previews[0].dataUrl).toMatch(/^data:image\//);

    const startW = ipc.startSurvey(windows[0].id, "L1", "width");
    await vi.advanceTimersByTimeAsync(350);
    await startW;
    await vi.advanceTimersByTimeAsync(2500);

    expect(progress.length).toBeGreaterThan(0);
    expect(finished).toHaveLength(1);
    expect(finished[0].axis).toBe("width");
    expect(finished[0].reason).toBe("edgeReached");

    const startH = ipc.startSurvey(windows[0].id, "L1", "height");
    await vi.advanceTimersByTimeAsync(350);
    await startH;
    await vi.advanceTimersByTimeAsync(2500);

    expect(finished).toHaveLength(2);
    expect(finished[1].axis).toBe("height");

    const statusP = ipc.getSurvey(
      windows[0].title,
      "L1",
      windows[0].clientSize,
      { origin: { x: 20, y: 40 }, size: { width: 820, height: 840 } },
    );
    await vi.advanceTimersByTimeAsync(350);
    const status = await statusP;
    expect(status?.valid).toBe(true);
    expect(status?.grid?.keyframes).toBeGreaterThan(0);

    const stopPrev = ipc.stopSurveyPreview();
    await vi.advanceTimersByTimeAsync(350);
    await stopPrev;

    offPrev();
    offProg();
    offDone();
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
