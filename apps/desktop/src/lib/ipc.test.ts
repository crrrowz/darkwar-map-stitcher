import { describe, expect, it } from "vitest";
import { backendAvailable, ipc, isCommandError } from "./ipc";
import { translate } from "./strings";

describe("ipc on the mock platform", () => {
  it("is not connected to a backend in tests", () => {
    expect(backendAvailable()).toBe(false);
  });

  it("lists mock windows with the WindowInfo shape", async () => {
    const windows = await ipc.listWindows();
    expect(windows.length).toBeGreaterThan(0);
    expect(windows[0]).toEqual({
      id: expect.any(String),
      title: "Dark War Survival",
      processName: expect.any(String),
      clientSize: { width: expect.any(Number), height: expect.any(Number) },
    });
  });

  it("rejects unbuilt commands with a not_implemented CommandError", async () => {
    const error = await ipc.stopCapture().then(
      () => null,
      (e: unknown) => e,
    );
    expect(isCommandError(error) && error.code).toBe("not_implemented");
  });
});

describe("translate", () => {
  it("fills placeholders and keeps unknown ones", () => {
    expect(translate("en", "windowSize", { w: 1920, h: 1080 })).toBe(
      "1920 × 1080 px",
    );
    expect(translate("ar", "selected", {})).toBe("المختارة: {title}");
  });
});
