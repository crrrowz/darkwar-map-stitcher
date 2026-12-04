import { desktopPlatform, isTauri } from "./desktop";
import { mockPlatform } from "./mock";
import type { Platform } from "./types";

export type { Platform };

/** Tauri when running inside the app; mock data in `pnpm dev:web` and plain browsers. */
export const platform: Platform =
  import.meta.env.MODE !== "web" && isTauri() ? desktopPlatform : mockPlatform;
