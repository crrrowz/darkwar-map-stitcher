import type { WindowInfo } from "../../lib/ipc";

export const OFFLINE_POLL_MS = 2000;
export const ONLINE_POLL_MS = 3000;

export type GameStatus =
  { kind: "offline"; error?: unknown } | { kind: "online"; window: WindowInfo };

export function actionsDisabledForStatus(status: GameStatus): boolean {
  return status.kind !== "online";
}

export interface GamePoller {
  start: () => void;
  stop: () => void;
  checkNow: () => Promise<void>;
  setProcessName: (processName: string) => void;
  markOffline: (error?: unknown) => void;
}

export function createGamePoller(opts: {
  initialProcessName: string;
  findGame: (processName: string) => Promise<WindowInfo | null>;
  onStatus: (status: GameStatus) => void;
}): GamePoller {
  let processName = opts.initialProcessName;
  let stopped = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let gen = 0;

  function clearTimer() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function schedule(ms: number) {
    clearTimer();
    if (stopped) return;
    timer = setTimeout(() => {
      void poll();
    }, ms);
  }

  async function poll() {
    if (stopped) return;
    const myGen = ++gen;
    clearTimer();
    try {
      const win = await opts.findGame(processName);
      if (stopped || myGen !== gen) return;
      if (win) {
        opts.onStatus({ kind: "online", window: win });
        schedule(ONLINE_POLL_MS);
      } else {
        opts.onStatus({ kind: "offline" });
        schedule(OFFLINE_POLL_MS);
      }
    } catch (error: unknown) {
      if (stopped || myGen !== gen) return;
      opts.onStatus({ kind: "offline", error });
      schedule(OFFLINE_POLL_MS);
    }
  }

  return {
    start() {
      stopped = false;
      void poll();
    },
    stop() {
      stopped = true;
      gen += 1;
      clearTimer();
    },
    checkNow() {
      return poll();
    },
    setProcessName(next: string) {
      processName = next;
      if (!stopped) {
        void poll();
      }
    },
    markOffline(error?: unknown) {
      gen += 1;
      opts.onStatus({ kind: "offline", error });
      schedule(OFFLINE_POLL_MS);
    },
  };
}
