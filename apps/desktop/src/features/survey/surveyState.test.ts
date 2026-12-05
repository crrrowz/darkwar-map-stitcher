import { describe, expect, it } from "vitest";
import type { SurveyStatus, WindowInfo } from "../../lib/ipc";
import {
  computeSurveyButtonStates,
  initialSurveyUiState,
  reduceSurveyEvent,
  willCalibrationInvalidateSurvey,
} from "./surveyState";

const WIN: WindowInfo = {
  id: "0x1",
  title: "DarkWar",
  processName: "DarkWar.exe",
  clientSize: { width: 900, height: 979 },
};

const VALID_SURVEY: SurveyStatus = {
  survey: {
    windowTitle: "DarkWar",
    level: "L1",
    clientSize: { width: 900, height: 979 },
    crop: { origin: { x: 20, y: 40 }, size: { width: 820, height: 840 } },
    widthPx: 9000,
    heightPx: 6000,
    strokes: 44,
    widthStrokes: 26,
    heightStrokes: 18,
    widthDurationMs: 26_000,
    heightDurationMs: 18_000,
    widthPartial: false,
    heightPartial: false,
    referenceFrameFile: "survey_L1_ref.bmp",
    date: "20261204-220000",
  },
  valid: true,
  invalidReason: null,
  grid: {
    columns: 16,
    rows: 11,
    keyframes: 176,
    expectedMinutes: 2.93,
    estimatedMb: 365.4,
  },
};

describe("surveyState", () => {
  it("handles every survey run and finish state via events", () => {
    let state = initialSurveyUiState();
    expect(state.kind).toBe("idle");

    state = reduceSurveyEvent(state, {
      kind: "survey-progress",
      axis: "width",
      phase: "seekingEdge",
      strokes: 2,
      lastStepPx: 300,
      totalPx: 0,
      confident: true,
    });
    expect(state).toEqual({
      kind: "running",
      axis: "width",
      phase: "seekingEdge",
      strokes: 2,
      lastStepPx: 300,
      totalPx: 0,
      confident: true,
    });

    state = reduceSurveyEvent(state, {
      kind: "survey-progress",
      axis: "width",
      phase: "measuring",
      strokes: 5,
      lastStepPx: 450,
      totalPx: 2170,
      confident: true,
    });
    expect(state.kind).toBe("running");

    for (const reason of [
      "edgeReached",
      "edgeReachedOrUnsure",
      "zoomChanged",
      "stopped",
      "hotkey",
      "focusLost",
      "cursorMoved",
      "windowClosed",
      "error",
    ] as const) {
      const done = reduceSurveyEvent(state, {
        kind: "survey-finished",
        axis: "width",
        reason,
        partial: reason !== "edgeReached" && reason !== "zoomChanged",
        totalPx: reason === "zoomChanged" ? 0 : 2170,
        strokes: 5,
        scaleStatus: reason === "zoomChanged" ? "zoomChanged" : "ok",
      });
      expect(done.kind).toBe("finished");
      if (done.kind === "finished") {
        expect(done.reason).toBe(reason);
      }
    }
  });

  it("computes survey button states across uncalibrated, ready, and running states", () => {
    const uncal = computeSurveyButtonStates({
      hasCalibration: false,
      uiState: { kind: "idle" },
      starting: false,
    });
    expect(uncal.measureDisabled).toBe(true);
    expect(uncal.stopVisible).toBe(false);
    expect(uncal.levelDisabled).toBe(false);

    const ready = computeSurveyButtonStates({
      hasCalibration: true,
      uiState: { kind: "idle" },
      starting: false,
    });
    expect(ready.measureDisabled).toBe(false);
    expect(ready.stopVisible).toBe(false);

    const running = computeSurveyButtonStates({
      hasCalibration: true,
      uiState: {
        kind: "running",
        axis: "height",
        phase: "measuring",
        strokes: 1,
        lastStepPx: 400,
        totalPx: 1200,
        confident: true,
      },
      starting: false,
    });
    expect(running.measureDisabled).toBe(true);
    expect(running.stopVisible).toBe(true);
    expect(running.levelDisabled).toBe(true);
  });

  it("detects when saving calibration invalidates an existing survey", () => {
    expect(willCalibrationInvalidateSurvey(null, WIN.clientSize)).toBe(false);
    expect(willCalibrationInvalidateSurvey(VALID_SURVEY, WIN.clientSize)).toBe(
      false,
    );
    expect(
      willCalibrationInvalidateSurvey(VALID_SURVEY, {
        width: 1280,
        height: 720,
      }),
    ).toBe(true);
  });
});
