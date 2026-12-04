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

export function resetMockState() {
  if (mockRecording) {
    clearInterval(mockRecording.timer);
    mockRecording = null;
  }
  mockListeners.clear();
  activeWindows = [...MOCK_WINDOWS];
  mockGameProcessName = "DarkWar.exe";
  mockTestFrameLevel = null;
  mockCalibrations.clear();
  mockPerspectives.clear();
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
