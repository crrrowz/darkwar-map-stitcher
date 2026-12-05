/**
 * Boundary guards (one-core-many-shells). Each test fails when a boundary leaks.
 */
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { STRINGS } from "./lib/strings";

const ROOT = resolve(import.meta.dirname, "..");
const SRC = join(ROOT, "src");

interface SourceFile {
  path: string; // relative to src/, forward slashes
  text: string;
}

function walk(dir: string, ext: RegExp): string[] {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) return walk(p, ext);
    return ext.test(p) ? [p] : [];
  });
}

function sources(ext: RegExp): SourceFile[] {
  return walk(SRC, ext)
    .map((p) => ({
      path: relative(SRC, p).split("\\").join("/"),
      text: readFileSync(p, "utf8"),
    }))
    .filter((f) => !/\.test\.tsx?$/.test(f.path));
}

const TS = /\.(ts|tsx)$/;

describe("guards", () => {
  it("finds source files", () => {
    expect(sources(TS).length).toBeGreaterThan(5);
  });

  it("imports @tauri-apps only inside src/platform/", () => {
    const sdk = /from\s+["']@tauri-apps\/|import\(\s*["']@tauri-apps\//;
    const offenders = sources(TS)
      .filter((f) => !f.path.startsWith("platform/"))
      .filter((f) => sdk.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  it("calls invoke/fetch only in src/lib/ipc.ts and src/platform/", () => {
    const raw = /\binvoke\s*[<(]|\bfetch\s*\(|__TAURI/;
    const offenders = sources(TS)
      .filter((f) => f.path !== "lib/ipc.ts" && !f.path.startsWith("platform/"))
      .filter((f) => raw.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  it("screens import the platform only through src/lib/ipc.ts", () => {
    const platformImport = /from\s+["'][./]*platform["'/]/;
    const offenders = sources(TS)
      .filter((f) => f.path !== "lib/ipc.ts" && !f.path.startsWith("platform/"))
      .filter((f) => platformImport.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  it("uses logical layout properties only (RTL)", () => {
    const physical =
      /\b(margin|padding|border)-(left|right)\b|(^|[\s;{])(left|right)\s*:|text-align:\s*(left|right)|\b(margin|padding)(Left|Right)\b/m;
    const offenders = sources(/\.(css|ts|tsx)$/)
      .filter((f) => physical.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  it("has the same, non-empty string keys in English and Arabic", () => {
    const en = Object.keys(STRINGS.en).sort();
    expect(Object.keys(STRINGS.ar).sort()).toEqual(en);
    for (const lang of ["en", "ar"] as const) {
      for (const [key, value] of Object.entries(STRINGS[lang])) {
        expect(value.trim(), `${lang}.${key}`).not.toBe("");
      }
    }
  });

  it("declares per-monitor DPI awareness in the Windows app manifest", () => {
    const tauri = join(ROOT, "src-tauri");
    const manifest = readFileSync(
      join(tauri, "windows-app-manifest.xml"),
      "utf8",
    );
    expect(manifest).toContain("<dpiAwareness");
    expect(manifest).toContain("PerMonitorV2");
    const build = readFileSync(join(tauri, "build.rs"), "utf8");
    expect(build).toContain('include_str!("windows-app-manifest.xml")');
  });
});
