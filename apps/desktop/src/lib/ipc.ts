/**
 * The one command list. Screens reach the backend only through `ipc` and the
 * `on*` event helpers. Shapes mirror the Rust types in `mapstitch-core` and
 * `apps/desktop/src-tauri/src/commands.rs` (hand-written for now; generating them
 * needs a new dependency such as ts-rs — owner decision pending).
 */
import { platform } from "../platform";

export interface Point {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Rect {
  origin: Point;
  size: Size;
}

export type ZoomLevel = "L1" | "L2";

export interface WindowInfo {
  /** Opaque handle as text (an HWND on Windows). */
  id: string;
  title: string;
  processName: string;
  /** Client area in physical pixels. */
  clientSize: Size;
}

export interface CalibrationInput {
  windowId: string;
  level: ZoomLevel;
  /** Clean map area in window client pixels. */
  crop: Rect;
}

export interface Calibration {
  clientSize: Size;
  level: ZoomLevel;
  crop: Rect;
}

export interface Perspective {
  centerX: number;
  centerY: number;
  tiltY: number;
  tiltX: number;
  shearX: number;
}

export interface SavedPerspective {
  level: ZoomLevel;
  clientSize: Size;
  cropSize: Size;
  perspective: Perspective;
  measuredAt: string;
  recordingFolder: string;
  rmsAfterPx: number;
  maxAfterPx: number;
}

export interface AppSettings {
  gameProcessName: string;
  testFrameLevel?: ZoomLevel;
}

export interface CaptureSettings {
  crop: Rect;
  level: ZoomLevel;
  /** Share of the crop neighbouring tiles overlap, 0.10–0.90. */
  overlap: number;
}

export interface StitchSummary {
  width: number;
  height: number;
  pyramidLevels: number;
}

export interface TestFrameResult {
  path: string;
  width: number;
  height: number;
  waitedMs: number | null;
}

export interface StartRecordingResult {
  folder: string;
}

export type RecordingStopReason =
  "stopped" | "capReached" | "windowClosed" | "error";

export type SurveyAxis = "width" | "height";
export type SurveyPhase = "seekingEdge" | "measuring";
export type SurveyStopReason =
  | "edgeReached"
  | "edgeReachedOrUnsure"
  | "zoomChanged"
  | "stopped"
  | "hotkey"
  | "focusLost"
  | "cursorMoved"
  | "windowClosed"
  | "error";
export type ScaleStatus = "ok" | "zoomChanged" | "inconclusive";
export type SurveyInvalidReason = "clientSizeChanged";

export interface SurveyRecord {
  windowTitle: string;
  level: ZoomLevel;
  clientSize: Size;
  crop: Rect;
  widthPx: number | null;
  heightPx: number | null;
  strokes: number;
  widthStrokes: number;
  heightStrokes: number;
  widthDurationMs: number;
  heightDurationMs: number;
  widthPartial: boolean;
  heightPartial: boolean;
  referenceFrameFile: string | null;
  date: string;
}

export interface GridEstimate {
  columns: number;
  rows: number;
  keyframes: number;
  expectedMinutes: number;
  estimatedMb: number;
}

export interface SurveyStatus {
  survey: SurveyRecord;
  valid: boolean;
  invalidReason: SurveyInvalidReason | null;
  grid: GridEstimate | null;
}

export interface PreviewResult {
  dataUrl: string;
  width: number;
  height: number;
  scale: number;
  clientSize: Size;
}

/** Error every command rejects with. `code` is translated by the UI. */
export interface CommandError {
  code: "not_implemented" | "invalid" | "port" | string;
  message: string;
}

export function isCommandError(e: unknown): e is CommandError {
  return (
    typeof e === "object" &&
    e !== null &&
    typeof (e as CommandError).code === "string"
  );
}

export const ipc = {
  listWindows: () => platform.invoke<WindowInfo[]>("list_windows"),
  findGame: (processName: string) =>
    platform.invoke<WindowInfo | null>("find_game", { processName }),
  getSettings: (windowTitle?: string) =>
    platform.invoke<AppSettings>("get_settings", { windowTitle }),
  saveSettings: (settings: AppSettings) =>
    platform.invoke<AppSettings>("save_settings", { settings }),
  saveTestFrame: (windowId: string, level: ZoomLevel = "L2") =>
    platform.invoke<TestFrameResult>("save_test_frame", { windowId, level }),
  capturePreview: (windowId: string) =>
    platform.invoke<PreviewResult>("capture_preview", { windowId }),
  saveCalibration: (input: CalibrationInput) =>
    platform.invoke<void>("save_calibration", { input }),
  loadCalibration: (windowTitle: string, level: ZoomLevel) =>
    platform.invoke<Calibration | null>("load_calibration", {
      windowTitle,
      level,
    }),
  fitPerspective: (folder: string, level: ZoomLevel) =>
    platform.invoke<SavedPerspective>("fit_perspective", { folder, level }),
  loadPerspective: (level: ZoomLevel, clientSize?: Size) =>
    platform.invoke<SavedPerspective | null>("load_perspective", {
      level,
      clientSize,
    }),
  /** Starts a full Run (D22); resolves with the output folder id (`output/<id>`). */
  startCapture: (windowId: string, level: ZoomLevel) =>
    platform.invoke<string>("start_capture", { windowId, level }),
  getResumableRun: (windowId: string, level: ZoomLevel) =>
    platform.invoke<ResumableRunInfo | null>("get_resumable_run", {
      windowId,
      level,
    }),
  continueCapture: (windowId: string, level: ZoomLevel, captureId: string) =>
    platform.invoke<string>("continue_capture", {
      windowId,
      level,
      captureId,
    }),
  stopCapture: () => platform.invoke<void>("stop_capture"),
  startRecording: (windowId: string, level: ZoomLevel) =>
    platform.invoke<StartRecordingResult>("start_recording", {
      windowId,
      level,
    }),
  stopRecording: () => platform.invoke<void>("stop_recording"),
  getSurvey: (
    windowTitle: string,
    level: ZoomLevel,
    clientSize?: Size,
    crop?: Rect,
  ) =>
    platform.invoke<SurveyStatus | null>("get_survey", {
      windowTitle,
      level,
      clientSize,
      crop,
    }),
  startSurveyPreview: (windowId: string, level: ZoomLevel) =>
    platform.invoke<void>("start_survey_preview", { windowId, level }),
  stopSurveyPreview: () => platform.invoke<void>("stop_survey_preview"),
  startSurvey: (windowId: string, level: ZoomLevel, axis: SurveyAxis) =>
    platform.invoke<void>("start_survey", { windowId, level, axis }),
  stopSurvey: () => platform.invoke<void>("stop_survey"),
  stitch: (captureId: string) =>
    platform.invoke<StitchSummary>("stitch", { captureId }),
  openOutput: (captureId: string) =>
    platform.invoke<void>("open_output", { captureId }),
};

// Events (payloads carry `kind` = the event name, as the core serializes them).
export interface CaptureProgress {
  kind: "capture-progress";
  rowsDone: number;
  tilesDone: number;
}

export interface CaptureFinished {
  kind: "capture-finished";
  captureId: string;
  tiles: number;
}

export interface StitchProgress {
  kind: "stitch-progress";
  done: number;
  total: number;
}

export interface RecordingProgress {
  kind: "recording-progress";
  frames: number;
  folder: string;
}

export interface RecordingFinished {
  kind: "recording-finished";
  frames: number;
  folder: string;
  reason: RecordingStopReason;
}

export interface SurveyPreview {
  kind: "survey-preview";
  dataUrl: string;
  width: number;
  height: number;
}

export interface SurveyProgress {
  kind: "survey-progress";
  axis: SurveyAxis;
  phase: SurveyPhase;
  strokes: number;
  lastStepPx: number;
  totalPx: number;
  confident: boolean;
}

export interface SurveyFinished {
  kind: "survey-finished";
  axis: SurveyAxis;
  reason: SurveyStopReason;
  partial: boolean;
  totalPx: number;
  strokes: number;
  scaleStatus: ScaleStatus | null;
}

export type RunPhase = "toCorner" | "capturing" | "saving";

export interface RunProgress {
  kind: "run-progress";
  phase: RunPhase;
  row: number;
  keyframes: number;
  estimate: number | null;
}

export interface ResumableRunInfo {
  captureId: string;
  level: ZoomLevel;
  keyframes: number;
  rows: number;
  currentRow: number;
  nextCol: number;
  forward: boolean;
  reason: SurveyStopReason;
  stopDetail: string | null;
  rebuiltFromManifest: boolean;
}

export interface RunFinished {
  kind: "run-finished";
  reason: SurveyStopReason;
  detail?: string | null;
  complete: boolean;
  rows: number;
  keyframes: number;
}

export interface MapReady {
  kind: "map-ready";
  captureId: string;
  width: number;
  height: number;
  keyframes: number;
  error: string | null;
}

export const onRunProgress = (h: (p: RunProgress) => void) =>
  platform.listen("run-progress", h);
export const onRunFinished = (h: (p: RunFinished) => void) =>
  platform.listen("run-finished", h);
export const onMapReady = (h: (p: MapReady) => void) =>
  platform.listen("map-ready", h);
export const onCaptureProgress = (h: (p: CaptureProgress) => void) =>
  platform.listen("capture-progress", h);
export const onCaptureFinished = (h: (p: CaptureFinished) => void) =>
  platform.listen("capture-finished", h);
export const onStitchProgress = (h: (p: StitchProgress) => void) =>
  platform.listen("stitch-progress", h);
export const onRecordingProgress = (h: (p: RecordingProgress) => void) =>
  platform.listen("recording-progress", h);
export const onRecordingFinished = (h: (p: RecordingFinished) => void) =>
  platform.listen("recording-finished", h);
export const onSurveyPreview = (h: (p: SurveyPreview) => void) =>
  platform.listen("survey-preview", h);
export const onSurveyProgress = (h: (p: SurveyProgress) => void) =>
  platform.listen("survey-progress", h);
export const onSurveyFinished = (h: (p: SurveyFinished) => void) =>
  platform.listen("survey-finished", h);

/** True when commands reach the real backend (false on mock data). */
export const backendAvailable = () => platform.isAvailable();
