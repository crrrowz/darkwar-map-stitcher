import type {
  MapReady,
  RunFinished,
  RunPhase,
  RunProgress,
  SurveyStopReason,
} from "../../lib/ipc";
import type { StringKey } from "../../lib/strings";

/** What the Run screen shows; driven by run-progress / run-finished / map-ready events. */
export type RunUi =
  | { state: "idle" }
  | { state: "starting" }
  | {
      state: "running";
      phase: RunPhase;
      row: number;
      keyframes: number;
      estimate: number | null;
    }
  | {
      state: "stitching";
      keyframes: number;
      reason: SurveyStopReason;
      detail: string | null;
      complete: boolean;
    }
  | {
      state: "done";
      captureId: string;
      width: number;
      height: number;
      keyframes: number;
      complete: boolean;
      reason: SurveyStopReason;
      detail: string | null;
      error: string | null;
    }
  | { state: "nothing"; reason: SurveyStopReason; detail: string | null }
  | { state: "error"; error: unknown };

export type RunEvent = RunProgress | RunFinished | MapReady;

export const isBusy = (ui: RunUi) =>
  ui.state === "starting" || ui.state === "running" || ui.state === "stitching";

export function reduceRun(ui: RunUi, ev: RunEvent): RunUi {
  switch (ev.kind) {
    case "run-progress":
      return {
        state: "running",
        phase: ev.phase,
        row: ev.row + 1,
        keyframes: ev.keyframes,
        estimate: ev.estimate,
      };
    case "run-finished":
      if (ev.keyframes === 0) {
        return {
          state: "nothing",
          reason: ev.reason,
          detail: ev.detail ?? null,
        };
      }
      return {
        state: "stitching",
        keyframes: ev.keyframes,
        reason: ev.reason,
        detail: ev.detail ?? null,
        complete: ev.complete,
      };
    case "map-ready": {
      const prev = ui.state === "stitching" ? ui : null;
      return {
        state: "done",
        captureId: ev.captureId,
        width: ev.width,
        height: ev.height,
        keyframes: ev.keyframes,
        complete: prev?.complete ?? true,
        reason: prev?.reason ?? "edgeReached",
        detail: prev?.detail ?? null,
        error: ev.error,
      };
    }
  }
}

/** Why a run stopped early, as a string key (`null` when it finished the whole map). */
export function runReasonKey(reason: SurveyStopReason): StringKey | null {
  switch (reason) {
    case "edgeReached":
      return null;
    case "hotkey":
      return "runWhyHotkey";
    case "focusLost":
      return "runWhyFocusLost";
    case "cursorMoved":
      return "runWhyCursorMoved";
    case "stopped":
      return "runWhyStopped";
    case "windowClosed":
      return "runWhyWindowClosed";
    case "edgeReachedOrUnsure":
    case "zoomChanged":
      return "runWhyUnsure";
    case "error":
      return "runWhyError";
  }
}
