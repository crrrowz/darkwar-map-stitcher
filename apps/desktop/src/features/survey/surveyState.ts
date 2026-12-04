import type {
  SurveyAxis,
  SurveyFinished,
  SurveyPhase,
  SurveyProgress,
  SurveyStatus,
  SurveyStopReason,
  Size,
} from "../../lib/ipc";

export type SurveyUiState =
  | { kind: "idle" }
  | {
      kind: "running";
      axis: SurveyAxis;
      phase: SurveyPhase;
      strokes: number;
      lastStepPx: number;
      totalPx: number;
      confident: boolean;
    }
  | {
      kind: "finished";
      axis: SurveyAxis;
      reason: SurveyStopReason;
      partial: boolean;
      totalPx: number;
      strokes: number;
    };

export interface SurveyButtonStates {
  measureDisabled: boolean;
  stopVisible: boolean;
  levelDisabled: boolean;
}

export function initialSurveyUiState(): SurveyUiState {
  return { kind: "idle" };
}

export function reduceSurveyEvent(
  _prev: SurveyUiState,
  event: SurveyProgress | SurveyFinished,
): SurveyUiState {
  if (event.kind === "survey-progress") {
    return {
      kind: "running",
      axis: event.axis,
      phase: event.phase,
      strokes: event.strokes,
      lastStepPx: event.lastStepPx,
      totalPx: event.totalPx,
      confident: event.confident,
    };
  }
  return {
    kind: "finished",
    axis: event.axis,
    reason: event.reason,
    partial: event.partial,
    totalPx: event.totalPx,
    strokes: event.strokes,
  };
}

export function computeSurveyButtonStates(input: {
  hasCalibration: boolean;
  uiState: SurveyUiState;
  starting: boolean;
}): SurveyButtonStates {
  const running = input.uiState.kind === "running";
  return {
    measureDisabled: !input.hasCalibration || running || input.starting,
    stopVisible: running,
    levelDisabled: running || input.starting,
  };
}

export function willCalibrationInvalidateSurvey(
  existing: SurveyStatus | null,
  newClientSize: Size,
): boolean {
  if (!existing) return false;
  return (
    existing.survey.clientSize.width !== newClientSize.width ||
    existing.survey.clientSize.height !== newClientSize.height
  );
}
