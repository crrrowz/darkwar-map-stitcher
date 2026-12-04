/** Everything host-specific the UI needs. Only `src/platform/` implements it. */
export interface Platform {
  readonly kind: "desktop" | "web";
  /** False when running on mock data (`pnpm dev:web`, tests). */
  isAvailable(): boolean;
  invoke<T>(command: string, args?: Record<string, unknown>): Promise<T>;
  /** Subscribe to a backend event; returns an unsubscribe function. */
  listen<T>(event: string, handler: (payload: T) => void): () => void;
}
