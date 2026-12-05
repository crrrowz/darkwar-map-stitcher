import { afterEach, describe, expect, it, vi } from "vitest";
import { ipc, type WindowInfo } from "../../lib/ipc";
import { resetMockState, setMockWindows } from "../../platform/mock";
import {
  actionsDisabledForStatus,
  createGamePoller,
  OFFLINE_POLL_MS,
  ONLINE_POLL_MS,
  type GameStatus,
} from "./gameStatus";

const DARKWAR: WindowInfo = {
  id: "0x000A0B12",
  title: "DarkWar",
  processName: "DarkWar.exe",
  clientSize: { width: 900, height: 979 },
};

describe("createGamePoller", () => {
  afterEach(() => {
    vi.useRealTimers();
    resetMockState();
  });

  it("transitions offline -> online within 2s and online -> offline within 3s", async () => {
    vi.useFakeTimers();
    setMockWindows([]);

    let latest: GameStatus = { kind: "offline" };
    const poller = createGamePoller({
      initialProcessName: "DarkWar.exe",
      findGame: (proc) => ipc.findGame(proc),
      onStatus: (s) => {
        latest = s;
      },
    });

    poller.start();
    // Initial check finishes (offline) + buttons disabled.
    await vi.advanceTimersByTimeAsync(400);
    expect(latest.kind).toBe("offline");
    expect(actionsDisabledForStatus(latest)).toBe(true);

    // Game opens: poller picks it up within 2 s.
    setMockWindows([DARKWAR]);
    await vi.advanceTimersByTimeAsync(OFFLINE_POLL_MS + 400);
    expect(latest).toEqual({ kind: "online", window: DARKWAR });
    expect(actionsDisabledForStatus(latest)).toBe(false);

    // Game closes: poller switches back to offline within 3 s.
    setMockWindows([]);
    await vi.advanceTimersByTimeAsync(ONLINE_POLL_MS + 400);
    expect(latest.kind).toBe("offline");
    expect(actionsDisabledForStatus(latest)).toBe(true);

    poller.stop();
  });

  it("uses saved gameProcessName setting when finding the game", async () => {
    const custom = {
      id: "0x00030F44",
      title: "Google Chrome",
      processName: "chrome.exe",
      clientSize: { width: 1600, height: 900 },
    };
    setMockWindows([DARKWAR, custom]);

    const saved = await ipc.saveSettings({ gameProcessName: "chrome.exe" });
    expect(saved.gameProcessName).toBe("chrome.exe");
    expect((await ipc.getSettings()).gameProcessName).toBe("chrome.exe");

    vi.useFakeTimers();
    let latest: GameStatus = { kind: "offline" };
    const poller = createGamePoller({
      initialProcessName: saved.gameProcessName,
      findGame: (proc) => ipc.findGame(proc),
      onStatus: (s) => {
        latest = s;
      },
    });

    poller.start();
    await vi.advanceTimersByTimeAsync(400);
    expect(latest).toEqual({ kind: "online", window: custom });
    poller.stop();
  });
});
