/** All UI text, English and Arabic. Screens use `useStrings()`, never literals. */

const en = {
  appName: "Map Stitcher",
  language: "العربية",
  mockBanner: "Mock data — not connected to the app backend.",
  pickTitle: "Pick the game window",
  pickHint:
    "Open Dark War Survival on its world map, then pick its window here.",
  gameCardTitle: "Game status",
  gameOnline: "Game: online — {title} {w} × {h}",
  gameOffline: "Game: offline — open Dark War Survival",
  gameOnlineHint: "Checking automatically every 3 s ({process}).",
  gameOfflineHint: "Waiting for {process} (checking every 2 s)…",
  checkNow: "Check now",
  settings: "Settings",
  closeSettings: "Close",
  gameProcessLabel: "Game process name",
  saveSettings: "Save",
  savedSettings: "Saved process name: {process}",
  showAllWindows: "Show all windows (debug)",
  hideAllWindows: "Hide all windows",
  refresh: "Refresh",
  loading: "Looking for windows…",
  empty: "No windows found. Open the game, then press Refresh.",
  windowSize: "{w} × {h} px",
  continue: "Continue to calibration",
  saveTestFrame: "Save test frame",
  savingTestFrame: "Saving test frame…",
  recordFrames: "Record frames",
  stopRecording: "Stop",
  recordingStarting: "Starting recording…",
  recordingProgress: "Recording — {frames} frames",
  recordingFinishedStopped: "Recorded {frames} frames to {folder}",
  recordingFinishedCap:
    "Recorded {frames} frames (300-frame limit) to {folder}",
  recordingFinishedWindowClosed:
    "Recording stopped (game window closed) — {frames} frames in {folder}",
  recordingFinishedError:
    "Recording stopped on error — {frames} frames in {folder}",
  recordNeedsCalibration: "Calibrate {level} before recording.",
  testLevelLabel: "Zoom level",
  testLevelShortL1: "L1",
  testLevelShortL2: "L2",
  savedTestFrame: "Saved {w} × {h} px frame to {path}",
  savedTestFrameStill:
    "Saved {w} × {h} px frame (settled in {ms} ms) to {path}",
  selected: "Selected: {title}",
  calibrationLater: "Calibration is not built yet (phase 2).",
  calibrateTitle: "Calibrate map area",
  calibrateHint:
    "Drag a box over the clean map area (exclude HUD panels and buttons).",
  back: "Back",
  saveCalibration: "Save calibration",
  savingCalibration: "Saving calibration…",
  savedCalibration: "Saved {level} calibration ({w} × {h} px).",
  refreshPreview: "Refresh preview",
  loadingPreview: "Capturing preview…",
  levelLabel: "Zoom level",
  levelL1: "L1 — World",
  levelL2: "L2 — Loot",
  cropNone: "No box selected yet. Drag on the preview.",
  cropReadout: "Crop: x={x}, y={y}, {w} × {h} px",
  cropTooSmall: "Box must be at least 64 × 64 px.",
  previewMeta: "{title} — {w} × {h} px (preview {scale}×)",
  errNotImplemented: "This action is not built yet.",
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
  gameCardTitle: "حالة اللعبة",
  gameOnline: "اللعبة: متصلة — {title} {w} × {h}",
  gameOffline: "اللعبة: غير متصلة — افتح Dark War Survival",
  gameOnlineHint: "يتم التحقق تلقائياً كل 3 ثوانٍ ({process}).",
  gameOfflineHint: "بانتظار {process} (التحقق كل ثانيتين)…",
  checkNow: "تحقق الآن",
  settings: "الإعدادات",
  closeSettings: "إغلاق",
  gameProcessLabel: "اسم عملية اللعبة",
  saveSettings: "حفظ",
  savedSettings: "تم حفظ اسم العملية: {process}",
  showAllWindows: "عرض كل النوافذ (للتشخيص)",
  hideAllWindows: "إخفاء كل النوافذ",
  refresh: "تحديث",
  loading: "جارٍ البحث عن النوافذ…",
  empty: "لم يتم العثور على نوافذ. افتح اللعبة ثم اضغط تحديث.",
  windowSize: "{w} × {h} بكسل",
  continue: "متابعة إلى المعايرة",
  saveTestFrame: "حفظ إطار تجريبي",
  savingTestFrame: "جارٍ حفظ الإطار التجريبي…",
  recordFrames: "تسجيل الإطارات",
  stopRecording: "إيقاف",
  recordingStarting: "جارٍ بدء التسجيل…",
  recordingProgress: "جارٍ التسجيل — {frames} إطار",
  recordingFinishedStopped: "تم تسجيل {frames} إطار في {folder}",
  recordingFinishedCap: "تم تسجيل {frames} إطار (الحد الأقصى 300) في {folder}",
  recordingFinishedWindowClosed:
    "توقف التسجيل (أُغلقت نافذة اللعبة) — {frames} إطار في {folder}",
  recordingFinishedError: "توقف التسجيل بسبب خطأ — {frames} إطار في {folder}",
  recordNeedsCalibration: "قم بمعايرة {level} قبل التسجيل.",
  testLevelLabel: "مستوى التكبير",
  testLevelShortL1: "L1",
  testLevelShortL2: "L2",
  savedTestFrame: "تم حفظ إطار بحجم {w} × {h} بكسل في {path}",
  savedTestFrameStill:
    "تم حفظ إطار بحجم {w} × {h} بكسل (استقر خلال {ms} مللي ثانية) في {path}",
  selected: "المختارة: {title}",
  calibrationLater: "المعايرة غير جاهزة بعد (المرحلة 2).",
  calibrateTitle: "معايرة منطقة الخريطة",
  calibrateHint:
    "اسحب مربعاً فوق منطقة الخريطة الصافية (استبعد القوائم والأزرار).",
  back: "رجوع",
  saveCalibration: "حفظ المعايرة",
  savingCalibration: "جارٍ حفظ المعايرة…",
  savedCalibration: "تم حفظ معايرة {level} ({w} × {h} بكسل).",
  refreshPreview: "تحديث المعاينة",
  loadingPreview: "جارٍ التقاط المعاينة…",
  levelLabel: "مستوى التكبير",
  levelL1: "L1 — العالم",
  levelL2: "L2 — الموارد",
  cropNone: "لم يتم تحديد مربع بعد. اسحب على المعاينة.",
  cropReadout: "القص: x={x}، y={y}، {w} × {h} بكسل",
  cropTooSmall: "يجب أن يكون المربع 64 × 64 بكسل على الأقل.",
  previewMeta: "{title} — {w} × {h} بكسل (معاينة {scale}×)",
  errNotImplemented: "هذا الإجراء غير جاهز بعد.",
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
