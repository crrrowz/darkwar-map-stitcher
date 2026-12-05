import { describe, expect, it } from "vitest";
import type { Calibration, WindowInfo } from "../../lib/ipc";
import {
  calibrationFitsWindow,
  canMeasurePerspective,
  computeGameCardButtonStates,
} from "./recordingState";

const WIN: WindowInfo = {
  id: "0x1",
  title: "DarkWar",
  processName: "DarkWar.exe",
  clientSize: { width: 900, height: 979 },
};

const CAL: Calibration = {
  clientSize: { width: 900, height: 979 },
  level: "L2",
  crop: { origin: { x: 60, y: 80 }, size: { width: 760, height: 800 } },
};

describe("recordingState", () => {
  it("checks whether a calibration matches the active window client size", () => {
    expect(calibrationFitsWindow(CAL, WIN)).toBe(true);
    expect(
      calibrationFitsWindow(CAL, {
        ...WIN,
        clientSize: { width: 800, height: 979 },
      }),
    ).toBe(false);
    expect(calibrationFitsWindow(null, WIN)).toBe(false);
    expect(calibrationFitsWindow(CAL, null)).toBe(false);
  });

  it("disables record button when offline or not calibrated, and swaps to stop while recording", () => {
    const offline = computeGameCardButtonStates({
      actionsDisabled: true,
      hasWindow: false,
      hasFittingCalibration: false,
      savingTestFrame: false,
      recording: { state: "idle" },
    });
    expect(offline.recordDisabled).toBe(true);
    expect(offline.saveTestDisabled).toBe(true);
    expect(offline.showStopButton).toBe(false);

    const notCalibrated = computeGameCardButtonStates({
      actionsDisabled: false,
      hasWindow: true,
      hasFittingCalibration: false,
      savingTestFrame: false,
      recording: { state: "idle" },
    });
    expect(notCalibrated.recordDisabled).toBe(true);
    expect(notCalibrated.saveTestDisabled).toBe(false);
    expect(notCalibrated.continueDisabled).toBe(false);

    const ready = computeGameCardButtonStates({
      actionsDisabled: false,
      hasWindow: true,
      hasFittingCalibration: true,
      savingTestFrame: false,
      recording: { state: "idle" },
    });
    expect(ready.recordDisabled).toBe(false);
    expect(ready.showStopButton).toBe(false);
    expect(ready.levelSwitchDisabled).toBe(false);

    const active = computeGameCardButtonStates({
      actionsDisabled: false,
      hasWindow: true,
      hasFittingCalibration: true,
      savingTestFrame: false,
      recording: { state: "recording", frames: 5, folder: "recordings/x" },
    });
    expect(active.showStopButton).toBe(true);
    expect(active.saveTestDisabled).toBe(true);
    expect(active.continueDisabled).toBe(true);
    expect(active.levelSwitchDisabled).toBe(true);
  });

  it("allows measuring perspective only after a recording finishes with frames", () => {
    expect(canMeasurePerspective({ state: "idle" })).toBe(false);
    expect(
      canMeasurePerspective({
        state: "recording",
        frames: 10,
        folder: "recordings/x",
      }),
    ).toBe(false);
    expect(
      canMeasurePerspective({
        state: "finished",
        frames: 1,
        folder: "recordings/x",
        reason: "stopped",
      }),
    ).toBe(false);
    expect(
      canMeasurePerspective({
        state: "finished",
        frames: 12,
        folder: "recordings/x",
        reason: "stopped",
      }),
    ).toBe(true);
  });
});
