import type { Calibration, WindowInfo } from "../../lib/ipc";

export type RecordingStopReason =
  "stopped" | "capReached" | "windowClosed" | "error";

export type RecordingUiState =
  | { state: "idle" }
  | { state: "starting" }
  | { state: "recording"; frames: number; folder: string }
  | {
      state: "finished";
      frames: number;
      folder: string;
      reason: RecordingStopReason;
    }
  | { state: "error"; error: unknown };

export interface GameCardButtonStates {
  saveTestDisabled: boolean;
  continueDisabled: boolean;
  recordDisabled: boolean;
  showStopButton: boolean;
  levelSwitchDisabled: boolean;
}

export function calibrationFitsWindow(
  calibration: Calibration | null,
  window: WindowInfo | null,
): boolean {
  if (!calibration || !window) return false;
  return (
    calibration.clientSize.width === window.clientSize.width &&
    calibration.clientSize.height === window.clientSize.height
  );
}

export function isRecordingActive(recording: RecordingUiState): boolean {
  return recording.state === "starting" || recording.state === "recording";
}

export function canMeasurePerspective(recording: RecordingUiState): boolean {
  return (
    recording.state === "finished" &&
    recording.frames >= 2 &&
    recording.reason !== "error"
  );
}

export function computeGameCardButtonStates(input: {
  actionsDisabled: boolean;
  hasWindow: boolean;
  hasFittingCalibration: boolean;
  savingTestFrame: boolean;
  recording: RecordingUiState;
}): GameCardButtonStates {
  const active = isRecordingActive(input.recording);
  if (active) {
    return {
      saveTestDisabled: true,
      continueDisabled: true,
      recordDisabled: true,
      showStopButton: input.recording.state === "recording",
      levelSwitchDisabled: true,
    };
  }
  const unavailable = input.actionsDisabled || !input.hasWindow;
  return {
    saveTestDisabled: unavailable || input.savingTestFrame,
    continueDisabled: unavailable,
    recordDisabled:
      unavailable || input.savingTestFrame || !input.hasFittingCalibration,
    showStopButton: false,
    levelSwitchDisabled: input.savingTestFrame,
  };
}
