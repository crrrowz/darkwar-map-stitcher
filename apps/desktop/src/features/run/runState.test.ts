import { describe, expect, it } from "vitest";
import type { SurveyStopReason } from "../../lib/ipc";
import { isBusy, reduceRun, runReasonKey, type RunUi } from "./runState";

describe("run screen state", () => {
  it("goes running -> stitching -> done for a full map", () => {
    let ui: RunUi = { state: "starting" };
    ui = reduceRun(ui, {
      kind: "run-progress",
      phase: "capturing",
      row: 0,
      keyframes: 3,
      estimate: 30,
    });
    expect(ui).toMatchObject({ state: "running", row: 1, keyframes: 3 });
    expect(isBusy(ui)).toBe(true);
    ui = reduceRun(ui, {
      kind: "run-finished",
      reason: "edgeReached",
      complete: true,
      rows: 5,
      keyframes: 30,
    });
    expect(ui).toMatchObject({ state: "stitching", keyframes: 30 });
    ui = reduceRun(ui, {
      kind: "map-ready",
      captureId: "20261205-010203_L1",
      width: 3100,
      height: 2200,
      keyframes: 30,
      error: null,
    });
    expect(ui).toMatchObject({
      state: "done",
      complete: true,
      reason: "edgeReached",
      width: 3100,
    });
    expect(isBusy(ui)).toBe(false);
  });

  it("a stop before any picture shows 'nothing'", () => {
    const ui = reduceRun(
      { state: "starting" },
      {
        kind: "run-finished",
        reason: "hotkey",
        complete: false,
        rows: 0,
        keyframes: 0,
      },
    );
    expect(ui).toEqual({ state: "nothing", reason: "hotkey", detail: null });
  });

  it("a stopped run still ends with a map and keeps the reason and stop detail", () => {
    let ui: RunUi = reduceRun(
      { state: "starting" },
      {
        kind: "run-finished",
        reason: "cursorMoved",
        detail:
          "cursor moved: expected (500, 400), actual (542, 410), dist 43 px",
        complete: false,
        rows: 2,
        keyframes: 9,
      },
    );
    ui = reduceRun(ui, {
      kind: "map-ready",
      captureId: "x",
      width: 1,
      height: 1,
      keyframes: 9,
      error: null,
    });
    expect(ui).toMatchObject({
      state: "done",
      complete: false,
      reason: "cursorMoved",
      detail:
        "cursor moved: expected (500, 400), actual (542, 410), dist 43 px",
    });
  });

  it("every stop reason has a message, and a full map has none", () => {
    const reasons: SurveyStopReason[] = [
      "edgeReachedOrUnsure",
      "zoomChanged",
      "stopped",
      "hotkey",
      "focusLost",
      "cursorMoved",
      "windowClosed",
      "error",
    ];
    for (const r of reasons) {
      expect(runReasonKey(r)).not.toBeNull();
    }
    expect(runReasonKey("edgeReached")).toBeNull();
  });
});
