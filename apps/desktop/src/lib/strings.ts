/** All UI text, English and Arabic. Screens use `useStrings()`, never literals. */

const en = {
  appName: "Map Stitcher",
  language: "العربية",
  mockBanner: "Mock data — not connected to the app backend.",
  pickTitle: "Pick the game window",
  pickHint:
    "Open Dark War Survival on its world map, then pick its window here.",
  refresh: "Refresh",
  loading: "Looking for windows…",
  empty: "No windows found. Open the game, then press Refresh.",
  windowSize: "{w} × {h} px",
  continue: "Continue to calibration",
  saveTestFrame: "Save test frame",
  savingTestFrame: "Saving test frame…",
  savedTestFrame: "Saved {w} × {h} px frame to {path}",
  selected: "Selected: {title}",
  calibrationLater: "Calibration is not built yet (phase 2).",
  errNotImplemented: "Listing windows is not built yet (phase 2).",
  errInvalid: "Invalid window or capture region: {message}",
  errPort: "Capture failed: {message}",
  errGeneric: "Something went wrong: {message}",
} as const;

export type StringKey = keyof typeof en;
export type Lang = "en" | "ar";

const ar: Record<StringKey, string> = {
  appName: "دامج الخريطة",
  language: "English",
  mockBanner: "بيانات تجريبية — غير متصل بخلفية التطبيق.",
  pickTitle: "اختر نافذة اللعبة",
  pickHint: "افتح Dark War Survival على خريطة العالم، ثم اختر نافذتها هنا.",
  refresh: "تحديث",
  loading: "جارٍ البحث عن النوافذ…",
  empty: "لم يتم العثور على نوافذ. افتح اللعبة ثم اضغط تحديث.",
  windowSize: "{w} × {h} بكسل",
  continue: "متابعة إلى المعايرة",
  saveTestFrame: "حفظ إطار تجريبي",
  savingTestFrame: "جارٍ حفظ الإطار التجريبي…",
  savedTestFrame: "تم حفظ إطار بحجم {w} × {h} بكسل في {path}",
  selected: "المختارة: {title}",
  calibrationLater: "المعايرة غير جاهزة بعد (المرحلة 2).",
  errNotImplemented: "عرض النوافذ غير جاهز بعد (المرحلة 2).",
  errInvalid: "نافذة أو منطقة التقاط غير صالحة: {message}",
  errPort: "فشل الالتقاط: {message}",
  errGeneric: "حدث خطأ: {message}",
};

export const STRINGS: Record<Lang, Record<StringKey, string>> = { en, ar };

export const DIR: Record<Lang, "ltr" | "rtl"> = { en: "ltr", ar: "rtl" };

/** Text for `key` in `lang`, with `{name}` placeholders filled from `vars`. */
export function translate(
  lang: Lang,
  key: StringKey,
  vars: Record<string, string | number> = {},
): string {
  return STRINGS[lang][key].replace(/\{(\w+)\}/g, (m, name: string) =>
    name in vars ? String(vars[name]) : m,
  );
}
