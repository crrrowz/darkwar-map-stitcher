import type { Platform } from "./types";

/** Mock data for `pnpm dev:web` and tests. Shapes match `src/lib/ipc.ts`. */
export const MOCK_WINDOWS = [
  {
    id: "0x000A0B12",
    title: "DarkWar",
    processName: "DarkWar.exe",
    clientSize: { width: 900, height: 979 },
  },
  {
    id: "0x00030F44",
    title: "Google Chrome",
    processName: "chrome.exe",
    clientSize: { width: 1600, height: 900 },
  },
  {
    id: "0x00051C20",
    title: "OBS Studio",
    processName: "obs64.exe",
    clientSize: { width: 1280, height: 720 },
  },
  {
    id: "0x0002A7D8",
    title: "Discord",
    processName: "Discord.exe",
    clientSize: { width: 1180, height: 760 },
  },
];

function mockMapSvgDataUrl(
  width: number,
  height: number,
  title: string,
): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
  <defs>
    <pattern id="grid" width="64" height="64" patternUnits="userSpaceOnUse">
      <rect width="64" height="64" fill="#1e2b24"/>
      <path d="M 64 0 L 0 0 0 64" fill="none" stroke="#2c3f34" stroke-width="1"/>
    </pattern>
  </defs>
  <rect width="${width}" height="${height}" fill="url(#grid)"/>
  <rect x="140" y="220" width="260" height="220" fill="#233d4d" fill-opacity="0.45" stroke="#4ea8de" stroke-width="2" stroke-dasharray="8 4"/>
  <circle cx="320" cy="460" r="18" fill="#c98a3c"/>
  <circle cx="520" cy="540" r="22" fill="#8b5cf6"/>
  <circle cx="420" cy="360" r="14" fill="#65a30d"/>
  <rect x="0" y="0" width="${width}" height="48" fill="#0f1419" fill-opacity="0.88"/>
  <text x="16" y="30" fill="#e8ecf1" font-size="18" font-family="sans-serif">${title} — #731</text>
  <rect x="12" y="64" width="150" height="190" rx="8" fill="#121820" fill-opacity="0.82"/>
  <text x="24" y="92" fill="#e0a23a" font-size="14" font-family="sans-serif">State 731</text>
  <rect x="${width - 156}" y="60" width="144" height="144" rx="8" fill="#121820" fill-opacity="0.85" stroke="#475569"/>
  <rect x="${width / 2 - 110}" y="${height - 46}" width="220" height="34" rx="6" fill="#121820" fill-opacity="0.88"/>
  <text x="${width / 2 - 70}" y="${height - 24}" fill="#e8ecf1" font-size="15" font-family="sans-serif">#731 (512, 480)</text>
  <rect x="${width - 120}" y="${height - 96}" width="104" height="80" rx="10" fill="#2b3340" fill-opacity="0.9"/>
  <text x="${width - 98}" y="${height - 50}" fill="#e8ecf1" font-size="14" font-family="sans-serif">Shelter</text>
</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

let activeWindows = [...MOCK_WINDOWS];
let mockGameProcessName = "DarkWar.exe";
let mockTestFrameLevel: "L1" | "L2" | null = null;
const mockListeners = new Map<string, Set<(payload: unknown) => void>>();

interface MockRecordingSession {
  folder: string;
  frames: number;
  timer: ReturnType<typeof setInterval>;
}
let mockRecording: MockRecordingSession | null = null;

interface MockSurveyRecord {
  windowTitle: string;
  level: "L1" | "L2";
  clientSize: { width: number; height: number };
  crop: {
    origin: { x: number; y: number };
    size: { width: number; height: number };
  };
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

interface MockSurveyRun {
  windowTitle: string;
  level: "L1" | "L2";
  clientSize: { width: number; height: number };
  crop: {
    origin: { x: number; y: number };
    size: { width: number; height: number };
  };
  axis: "width" | "height";
  strokes: number;
  totalPx: number;
  timer: ReturnType<typeof setInterval>;
}

let mockPreviewTimer: ReturnType<typeof setInterval> | null = null;
let mockPreviewTick = 0;
let mockSurveyRun: MockSurveyRun | null = null;
const mockSurveys = new Map<string, MockSurveyRecord>();

function mockCropPreviewDataUrl(
  width: number,
  height: number,
  tick: number,
): string {
  const shift = (tick * 24) % 64;
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">
  <defs>
    <pattern id="g" width="64" height="64" patternUnits="userSpaceOnUse" patternTransform="translate(${-shift} 0)">
      <rect width="64" height="64" fill="#1e2b24"/>
      <path d="M 64 0 L 0 0 0 64" fill="none" stroke="#2c3f34" stroke-width="1"/>
    </pattern>
  </defs>
  <rect width="${width}" height="${height}" fill="url(#g)"/>
  <circle cx="${180 - shift}" cy="${Math.round(height * 0.45)}" r="16" fill="#c98a3c"/>
  <circle cx="${310 - shift}" cy="${Math.round(height * 0.6)}" r="20" fill="#8b5cf6"/>
  <rect x="14" y="14" width="120" height="24" rx="4" fill="#121820" fill-opacity="0.8"/>
  <text x="22" y="31" fill="#e8ecf1" font-size="12" font-family="sans-serif">Live crop #${tick}</text>
</svg>`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
}

function stopMockSurveyPreview() {
  if (mockPreviewTimer) {
    clearInterval(mockPreviewTimer);
    mockPreviewTimer = null;
  }
}

function finishMockSurvey(
  reason:
    | "edgeReached"
    | "edgeReachedOrUnsure"
    | "zoomChanged"
    | "stopped"
    | "hotkey"
    | "focusLost"
    | "cursorMoved"
    | "windowClosed"
    | "error",
) {
  if (!mockSurveyRun) return;
  const run = mockSurveyRun;
  mockSurveyRun = null;
  clearInterval(run.timer);

  const partial = reason !== "edgeReached" && reason !== "zoomChanged";
  const key = calKey(run.windowTitle, run.level);
  const prev = mockSurveys.get(key);
  const sameWindow =
    prev &&
    prev.clientSize.width === run.clientSize.width &&
    prev.clientSize.height === run.clientSize.height;

  const rec: MockSurveyRecord = sameWindow
    ? { ...prev, crop: run.crop, date: "20261204-220000" }
    : {
        windowTitle: run.windowTitle,
        level: run.level,
        clientSize: run.clientSize,
        crop: run.crop,
        widthPx: null,
        heightPx: null,
        strokes: 0,
        widthStrokes: 0,
        heightStrokes: 0,
        widthDurationMs: 0,
        heightDurationMs: 0,
        widthPartial: false,
        heightPartial: false,
        referenceFrameFile: `survey_${run.level}_ref.bmp`,
        date: "20261204-220000",
      };

  if (run.axis === "width") {
    rec.widthPx = run.totalPx;
    rec.widthStrokes = run.strokes;
    rec.widthDurationMs = run.strokes * 650;
    rec.widthPartial = partial;
  } else {
    rec.heightPx = run.totalPx;
    rec.heightStrokes = run.strokes;
    rec.heightDurationMs = run.strokes * 650;
    rec.heightPartial = partial;
  }
  rec.strokes = rec.widthStrokes + rec.heightStrokes;
  mockSurveys.set(key, rec);

  emitMockEvent("survey-finished", {
    kind: "survey-finished",
    axis: run.axis,
    reason,
    partial,
    totalPx: run.totalPx,
    strokes: run.strokes,
    scaleStatus: reason === "zoomChanged" ? "zoomChanged" : "ok",
  });
}

function emitMockEvent(event: string, payload: unknown) {
  const handlersForEvent = mockListeners.get(event);
  if (!handlersForEvent) return;
  for (const handler of [...handlersForEvent]) {
    handler(payload);
  }
}

function finishMockRecording(
  reason: "stopped" | "capReached" | "windowClosed" | "error",
) {
  if (!mockRecording) return;
  const session = mockRecording;
  mockRecording = null;
  clearInterval(session.timer);
  emitMockEvent("recording-finished", {
    kind: "recording-finished",
    frames: session.frames,
    folder: session.folder,
    reason,
  });
}

export function setMockWindows(windows: typeof MOCK_WINDOWS) {
  activeWindows = [...windows];
}

let mockRun: {
  captureId: string;
  level: string;
  keyframes: number;
  timer: ReturnType<typeof setInterval>;
} | null = null;

let mockStoppedRun: {
  captureId: string;
  level: string;
  keyframes: number;
  rows: number;
  currentRow: number;
  nextCol: number;
  forward: boolean;
  reason: string;
  stopDetail: string | null;
  rebuiltFromManifest: boolean;
} | null = null;

/** Ends the mock Run like the shell does: run-finished, then map-ready when pictures exist. */
function finishMockRun(reason: string, complete: boolean) {
  if (!mockRun) return;
  clearInterval(mockRun.timer);
  const { captureId, level, keyframes } = mockRun;
  const rows = Math.max(1, Math.ceil(keyframes / 6));
  mockRun = null;
  if (complete || keyframes === 0) {
    if (mockStoppedRun?.captureId === captureId) {
      mockStoppedRun = null;
    }
  } else {
    mockStoppedRun = {
      captureId,
      level,
      keyframes,
      rows,
      currentRow: rows - 1,
      nextCol: keyframes % 6 || 6,
      forward: (rows - 1) % 2 === 0,
      reason,
      stopDetail: null,
      rebuiltFromManifest: false,
    };
  }
  emitMockEvent("run-finished", {
    kind: "run-finished",
    reason,
    detail: null,
    complete,
    rows,
    keyframes,
  });
  if (keyframes > 0) {
    emitMockEvent("map-ready", {
      kind: "map-ready",
      captureId,
      width: complete ? 3100 : 1200,
      height: complete ? 2200 : 700,
      keyframes,
      error: null,
    });
  }
}

export function resetMockState() {
  if (mockRun) {
    clearInterval(mockRun.timer);
    mockRun = null;
  }
  mockStoppedRun = null;
  if (mockRecording) {
    clearInterval(mockRecording.timer);
    mockRecording = null;
  }
  stopMockSurveyPreview();
  if (mockSurveyRun) {
    clearInterval(mockSurveyRun.timer);
    mockSurveyRun = null;
  }
  mockPreviewTick = 0;
  mockListeners.clear();
  activeWindows = [...MOCK_WINDOWS];
  mockGameProcessName = "DarkWar.exe";
  mockTestFrameLevel = null;
  mockCalibrations.clear();
  mockPerspectives.clear();
  mockSurveys.clear();
}

const mockPerspectives = new Map<
  string,
  {
    level: string;
    clientSize: { width: number; height: number };
    cropSize: { width: number; height: number };
    perspective: {
      centerX: number;
      centerY: number;
      tiltY: number;
      tiltX: number;
      shearX: number;
    };
    measuredAt: string;
    recordingFolder: string;
    rmsAfterPx: number;
    maxAfterPx: number;
  }
>();

function perspKey(
  level: string,
  clientSize: { width: number; height: number },
): string {
  return `${level}::${clientSize.width}x${clientSize.height}`;
}

const mockCalibrations = new Map<
  string,
  {
    clientSize: { width: number; height: number };
    level: string;
    crop: {
      origin: { x: number; y: number };
      size: { width: number; height: number };
    };
  }
>();

function calKey(title: string, level: string): string {
  return `${title}::${level}`;
}

const handlers: Record<string, (args?: Record<string, unknown>) => unknown> = {
  list_windows: () => activeWindows,
  find_game: (args) => {
    const raw =
      typeof args?.processName === "string" ? args.processName.trim() : "";
    if (!raw) return null;
    const base = raw.split(/[\\/]/).pop() ?? raw;
    const target = base.toLowerCase();
    const matches = activeWindows.filter(
      (w) => w.processName.toLowerCase() === target,
    );
    if (matches.length === 0) return null;
    return matches.reduce((best, cur) =>
      cur.clientSize.width * cur.clientSize.height >
      best.clientSize.width * best.clientSize.height
        ? cur
        : best,
    );
  },
  get_settings: (args) => {
    const title =
      typeof args?.windowTitle === "string" ? args.windowTitle : undefined;
    let level = mockTestFrameLevel;
    if (!level && title) {
      const entries = [...mockCalibrations.values()].filter((_, idx) =>
        [...mockCalibrations.keys()][idx].startsWith(`${title}::`),
      );
      const last = entries[entries.length - 1];
      if (last && (last.level === "L1" || last.level === "L2")) {
        level = last.level;
      }
    }
    return {
      gameProcessName: mockGameProcessName,
      testFrameLevel: level ?? "L2",
    };
  },
  save_settings: (args) => {
    const s = args?.settings as
      { gameProcessName?: string; testFrameLevel?: "L1" | "L2" } | undefined;
    const trimmed = (s?.gameProcessName ?? "").trim();
    if (!trimmed) {
      throw { code: "invalid", message: "game process name must not be empty" };
    }
    mockGameProcessName = trimmed;
    if (s?.testFrameLevel === "L1" || s?.testFrameLevel === "L2") {
      mockTestFrameLevel = s.testFrameLevel;
    }
    return {
      gameProcessName: mockGameProcessName,
      testFrameLevel: mockTestFrameLevel ?? "L2",
    };
  },
  save_test_frame: (args) => {
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    mockTestFrameLevel = level;
    const cal = mockCalibrations.get(calKey(win.title, level));
    const fits =
      cal &&
      cal.clientSize.width === win.clientSize.width &&
      cal.clientSize.height === win.clientSize.height;
    return {
      path: "output/debug/mock-20261204-120000.bmp",
      width: fits ? cal.crop.size.width : win.clientSize.width,
      height: fits ? cal.crop.size.height : win.clientSize.height,
      waitedMs: fits ? 100 : null,
    };
  },
  capture_preview: (args) => {
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    const scale = Math.max(1, Math.ceil(win.clientSize.width / 1280));
    const width = Math.floor(win.clientSize.width / scale);
    const height = Math.floor(win.clientSize.height / scale);
    return {
      dataUrl: mockMapSvgDataUrl(width, height, win.title),
      width,
      height,
      scale,
      clientSize: win.clientSize,
    };
  },
  save_calibration: (args) => {
    const input = args?.input as
      | {
          windowId?: string;
          level?: string;
          crop?: {
            origin: { x: number; y: number };
            size: { width: number; height: number };
          };
        }
      | undefined;
    const win = activeWindows.find((w) => w.id === input?.windowId);
    if (!win || !input?.level || !input.crop) {
      throw { code: "invalid", message: "mock: invalid calibration input" };
    }
    if (input.crop.size.width < 64 || input.crop.size.height < 64) {
      throw { code: "invalid", message: "mock: crop smaller than 64x64" };
    }
    mockCalibrations.set(calKey(win.title, input.level), {
      clientSize: win.clientSize,
      level: input.level,
      crop: input.crop,
    });
    if (input.level === "L1" || input.level === "L2") {
      mockTestFrameLevel = input.level;
    }
    return null;
  },
  load_calibration: (args) => {
    const title = typeof args?.windowTitle === "string" ? args.windowTitle : "";
    const level = typeof args?.level === "string" ? args.level : "";
    return mockCalibrations.get(calKey(title, level)) ?? null;
  },
  fit_perspective: (args) => {
    const folder = typeof args?.folder === "string" ? args.folder.trim() : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    if (
      !folder ||
      folder.includes("..") ||
      folder.startsWith("/") ||
      folder.startsWith("\\")
    ) {
      throw { code: "invalid", message: `mock: invalid folder ${folder}` };
    }
    const matchingCal = [...mockCalibrations.values()]
      .reverse()
      .find((c) => c.level === level);
    const clientSize = matchingCal?.clientSize ?? { width: 900, height: 979 };
    const cropSize = matchingCal?.crop.size ?? { width: 611, height: 862 };
    const saved = {
      level,
      clientSize,
      cropSize,
      perspective: {
        centerX: cropSize.width * 0.5,
        centerY: cropSize.height * 0.5,
        tiltY: 1.82e-4,
        tiltX: -1.5e-6,
        shearX: 0,
      },
      measuredAt: "20261204-120500",
      recordingFolder: folder,
      rmsAfterPx: 0.48,
      maxAfterPx: 1.45,
    };
    mockPerspectives.set(perspKey(level, clientSize), saved);
    return saved;
  },
  load_perspective: (args) => {
    const level = typeof args?.level === "string" ? args.level : "";
    const clientSize = args?.clientSize as
      { width: number; height: number } | undefined;
    if (clientSize) {
      return mockPerspectives.get(perspKey(level, clientSize)) ?? null;
    }
    return (
      [...mockPerspectives.values()].reverse().find((p) => p.level === level) ??
      null
    );
  },
  start_recording: (args) => {
    if (mockRecording) {
      throw { code: "invalid", message: "recording is already running" };
    }
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    const cal = mockCalibrations.get(calKey(win.title, level));
    const fits =
      cal &&
      cal.clientSize.width === win.clientSize.width &&
      cal.clientSize.height === win.clientSize.height;
    if (!fits) {
      throw {
        code: "invalid",
        message: `no fitting ${level} calibration for ${win.title}`,
      };
    }
    mockTestFrameLevel = level;
    const folder = `recordings/mock-20261204-120000_${level}`;
    const timer = setInterval(() => {
      if (!mockRecording) return;
      mockRecording.frames += 1;
      emitMockEvent("recording-progress", {
        kind: "recording-progress",
        frames: mockRecording.frames,
        folder: mockRecording.folder,
      });
      if (mockRecording.frames >= 300) {
        finishMockRecording("capReached");
      }
    }, 250);
    mockRecording = { folder, frames: 0, timer };
    return { folder };
  },
  stop_recording: () => {
    finishMockRecording("stopped");
    return undefined;
  },
  get_survey: (args) => {
    const title = typeof args?.windowTitle === "string" ? args.windowTitle : "";
    const level = typeof args?.level === "string" ? args.level : "";
    const rec = mockSurveys.get(calKey(title, level));
    if (!rec) return null;
    const clientSize =
      (args?.clientSize as { width: number; height: number } | undefined) ??
      rec.clientSize;
    const crop =
      (args?.crop as
        | {
            origin: { x: number; y: number };
            size: { width: number; height: number };
          }
        | undefined) ?? rec.crop;
    const valid =
      rec.clientSize.width === clientSize.width &&
      rec.clientSize.height === clientSize.height;
    if (!valid) {
      return {
        survey: rec,
        valid: false,
        invalidReason: "clientSizeChanged",
        grid: null,
      };
    }
    let grid = null;
    if (rec.widthPx && rec.heightPx) {
      const stepX = Math.max(1, Math.floor(crop.size.width * 0.65));
      const stepY = Math.max(1, Math.floor(crop.size.height * 0.65));
      const columns =
        rec.widthPx <= crop.size.width
          ? 1
          : 1 + Math.ceil((rec.widthPx - crop.size.width) / stepX);
      const rows =
        rec.heightPx <= crop.size.height
          ? 1
          : 1 + Math.ceil((rec.heightPx - crop.size.height) / stepY);
      const keyframes = columns * rows;
      const totalStrokes = rec.widthStrokes + rec.heightStrokes;
      const totalMs = rec.widthDurationMs + rec.heightDurationMs;
      const avgStrokeMs =
        totalStrokes > 0 && totalMs > 0 ? totalMs / totalStrokes : 1000;
      const expectedMinutes = (keyframes * avgStrokeMs) / 60_000;
      const stride = (crop.size.width * 3 + 3) & ~3;
      const bmpBytes = 54 + stride * crop.size.height;
      const estimatedMb =
        (keyframes * bmpBytes + (rec.widthPx * rec.heightPx) / 5) /
        (1024 * 1024);
      grid = { columns, rows, keyframes, expectedMinutes, estimatedMb };
    }
    return {
      survey: rec,
      valid: true,
      invalidReason: null,
      grid,
    };
  },
  start_survey_preview: (args) => {
    stopMockSurveyPreview();
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    const cal = mockCalibrations.get(calKey(win.title, level));
    const pw = Math.min(480, cal ? cal.crop.size.width : win.clientSize.width);
    const ph = Math.min(
      520,
      cal ? cal.crop.size.height : win.clientSize.height,
    );
    mockPreviewTimer = setInterval(() => {
      mockPreviewTick += 1;
      emitMockEvent("survey-preview", {
        kind: "survey-preview",
        dataUrl: mockCropPreviewDataUrl(pw, ph, mockPreviewTick),
        width: pw,
        height: ph,
      });
    }, 200);
    return undefined;
  },
  stop_survey_preview: () => {
    stopMockSurveyPreview();
    return undefined;
  },
  start_survey: (args) => {
    if (mockSurveyRun) {
      throw { code: "invalid", message: "survey pass is already running" };
    }
    stopMockSurveyPreview();
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const axis: "width" | "height" =
      args?.axis === "height" ? "height" : "width";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    const cal = mockCalibrations.get(calKey(win.title, level));
    const fits =
      cal &&
      cal.clientSize.width === win.clientSize.width &&
      cal.clientSize.height === win.clientSize.height;
    if (!fits) {
      throw {
        code: "invalid",
        message: `no fitting ${level} calibration for ${win.title}`,
      };
    }
    const cropAxis =
      axis === "width" ? cal.crop.size.width : cal.crop.size.height;
    const stepPx = Math.round(cropAxis * 0.55);
    const targetPx = level === "L1" ? (axis === "width" ? 4500 : 3800) : 15000;
    const maxStrokes = 5;
    const pw = Math.min(480, cal.crop.size.width);
    const ph = Math.min(520, cal.crop.size.height);

    mockSurveyRun = {
      windowTitle: win.title,
      level,
      clientSize: win.clientSize,
      crop: cal.crop,
      axis,
      strokes: 0,
      totalPx: cropAxis,
      timer: setInterval(() => {
        if (!mockSurveyRun) return;
        mockSurveyRun.strokes += 1;
        mockPreviewTick += 1;
        emitMockEvent("survey-preview", {
          kind: "survey-preview",
          dataUrl: mockCropPreviewDataUrl(pw, ph, mockPreviewTick),
          width: pw,
          height: ph,
        });
        const remaining = targetPx - mockSurveyRun.totalPx;
        const delta =
          mockSurveyRun.strokes >= maxStrokes
            ? Math.max(0, remaining)
            : Math.min(stepPx, Math.max(0, remaining));
        mockSurveyRun.totalPx += delta;
        emitMockEvent("survey-progress", {
          kind: "survey-progress",
          axis: mockSurveyRun.axis,
          phase: "measuring",
          strokes: mockSurveyRun.strokes,
          lastStepPx: delta,
          totalPx: mockSurveyRun.totalPx,
          confident: true,
        });
        if (mockSurveyRun.strokes >= maxStrokes) {
          mockSurveyRun.totalPx = targetPx;
          finishMockSurvey("edgeReached");
        }
      }, 300),
    };
    return undefined;
  },
  stop_survey: () => {
    finishMockSurvey("stopped");
    return undefined;
  },
  start_capture: (args) => {
    if (mockRun || mockSurveyRun) {
      throw { code: "invalid", message: "a survey or run is already running" };
    }
    stopMockSurveyPreview();
    const id = typeof args?.windowId === "string" ? args.windowId : "";
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const win = activeWindows.find((w) => w.id === id);
    if (!win) {
      throw { code: "invalid", message: `mock: unknown window ${id}` };
    }
    const captureId = `20261205-000000_${level}`;
    let tick = 0;
    mockRun = {
      captureId,
      level,
      keyframes: 0,
      timer: setInterval(() => {
        if (!mockRun) return;
        tick += 1;
        if (tick <= 2) {
          emitMockEvent("run-progress", {
            kind: "run-progress",
            phase: "toCorner",
            row: 0,
            keyframes: 0,
            estimate: 12,
          });
          return;
        }
        mockRun.keyframes += 1;
        emitMockEvent("run-progress", {
          kind: "run-progress",
          phase: "capturing",
          row: Math.floor((mockRun.keyframes - 1) / 6),
          keyframes: mockRun.keyframes,
          estimate: 12,
        });
        if (mockRun.keyframes >= 12) {
          finishMockRun("edgeReached", true);
        }
      }, 250),
    };
    return captureId;
  },
  get_resumable_run: (args) => {
    const level = args?.level === "L1" ? "L1" : "L2";
    if (!mockStoppedRun || mockStoppedRun.level !== level) return null;
    return mockStoppedRun;
  },
  continue_capture: (args) => {
    if (mockRun || mockSurveyRun) {
      throw { code: "invalid", message: "a survey or run is already running" };
    }
    const level: "L1" | "L2" = args?.level === "L1" ? "L1" : "L2";
    const captureId =
      typeof args?.captureId === "string"
        ? args.captureId
        : (mockStoppedRun?.captureId ?? "");
    if (!mockStoppedRun || mockStoppedRun.captureId !== captureId) {
      throw {
        code: "invalid",
        message: "the game view moved; start a new Run",
      };
    }
    stopMockSurveyPreview();
    const initial = mockStoppedRun.keyframes;
    mockRun = {
      captureId,
      level,
      keyframes: initial,
      timer: setInterval(() => {
        if (!mockRun) return;
        mockRun.keyframes += 1;
        emitMockEvent("run-progress", {
          kind: "run-progress",
          phase: "capturing",
          row: Math.floor((mockRun.keyframes - 1) / 6),
          keyframes: mockRun.keyframes,
          estimate: 12,
        });
        if (mockRun.keyframes >= 12) {
          finishMockRun("edgeReached", true);
        }
      }, 250),
    };
    return captureId;
  },
  stop_capture: () => {
    finishMockRun("stopped", false);
    return undefined;
  },
  stitch: (args) => {
    const id = typeof args?.captureId === "string" ? args.captureId : "";
    if (!id || id.includes("/") || id.includes("\\") || id.includes("..")) {
      throw { code: "invalid", message: `mock: invalid captureId ${id}` };
    }
    return {
      width: 6000,
      height: 4000,
      pyramidLevels: 14,
    };
  },
  open_output: (args) => {
    const id = typeof args?.captureId === "string" ? args.captureId : "";
    if (!id || id.includes("/") || id.includes("\\") || id.includes("..")) {
      throw { code: "invalid", message: `mock: invalid captureId ${id}` };
    }
    return undefined;
  },
};

export const mockPlatform: Platform = {
  kind: "web",
  isAvailable: () => false,
  invoke: async <T>(command: string, args?: Record<string, unknown>) => {
    await new Promise((r) => setTimeout(r, 300));
    const handler = handlers[command];
    if (!handler) {
      throw { code: "not_implemented", message: `mock: ${command}` };
    }
    return handler(args) as T;
  },
  listen: <T>(event: string, handler: (payload: T) => void) => {
    let set = mockListeners.get(event);
    if (!set) {
      set = new Set();
      mockListeners.set(event, set);
    }
    const wrapped = (payload: unknown) => handler(payload as T);
    set.add(wrapped);
    return () => {
      set?.delete(wrapped);
    };
  },
};
