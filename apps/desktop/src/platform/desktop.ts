import { invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Platform } from "./types";

export { isTauri };

export const desktopPlatform: Platform = {
  kind: "desktop",
  isAvailable: () => true,
  invoke: <T>(command: string, args?: Record<string, unknown>) =>
    invoke<T>(command, args),
  listen: <T>(event: string, handler: (payload: T) => void) => {
    const unlisten = listen<T>(event, (e) => handler(e.payload));
    return () => {
      void unlisten.then((stop) => stop());
    };
  },
};
