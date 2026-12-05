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
  runMap: "Run — make the map",
  runTitle: "Make the map",
  runHint:
    "The app moves to the top-left corner, sweeps the map row by row, then joins the pictures into a map. Keep the game open; press F9 or move the mouse to stop.",
  runStart: "Run",
  runStop: "Stop (F9)",
  runBack: "Back",
  runNeedsCalibration: "Calibrate {level} first, then press Run.",
  runToCorner: "Moving to the top-left corner…",
  runCapturing: "Row {row} — picture {keyframes}",
  runCapturingOf: "Row {row} — picture {keyframes} of about {estimate}",
  runSaving: "Saving row {row}…",
  runStitching: "Joining {keyframes} pictures into a map…",
  runDone: "Map ready: {w} × {h} px from {keyframes} pictures.",
  runDoneStopped:
    "Stopped — the map was made from the {keyframes} pictures taken so far ({w} × {h} px).",
  runNothing: "Stopped before any picture was taken.",
  runStitchFailed: "The pictures are saved, but joining them failed: {message}",
  runWhyHotkey: "Stopped by F9.",
  runWhyFocusLost: "Stopped because the game window lost focus.",
  runWhyCursorMoved: "Stopped because the mouse was moved.",
  runWhyStopped: "Stopped.",
  runWhyWindowClosed: "Stopped because the game window closed.",
  runWhyUnsure: "Stopped: the map kept moving without reaching an edge.",
  runWhyError: "Stopped on an error.",
  runFolder: "Folder: output\\{id}",
  runOpen: "Open in Chrome",
  runContinue: "Continue last run",
  runContinueInfo:
    "Paused run ready ({id}): {keyframes} keyframes (row {row}, col {col}).",
  runContinueRebuilt:
    "Recovered paused run ({id}): {keyframes} keyframes from manifest.",
  advanced: "Advanced (testing tools)",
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
  perspectiveStatus: "Perspective ({level}): {state}",
  perspectiveMeasured: "measured",
  perspectiveNotMeasured: "not measured",
  measurePerspective: "Measure perspective from this recording",
  measuringPerspective: "Measuring perspective…",
  measuredPerspectiveResult:
    "Measured {level} perspective (RMS {rms} px, max {max} px).",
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
  surveyMap: "Measure map",
  surveyTitle: "Measure the map",
  surveyHint:
    "Streams the calibrated crop and pans with the mouse to measure full width and height.",
  surveyF9Hint:
    "Press Stop or F9 at any time (also stops if the game loses focus or you move the mouse).",
  measureWidth: "Measure width",
  measureHeight: "Measure height",
  stopSurvey: "Stop (F9)",
  surveyStarting: "Starting pass…",
  surveyNeedsCalibration:
    "Calibrate {level} for the current window size before measuring.",
  surveyGoCalibrate: "Open calibration",
  surveyPreviewWaiting: "Starting live crop stream (~5 fps)…",
  surveyLiveSeeking:
    "Moving to start edge — {strokes} strokes (step {step} px)",
  surveyLiveMeasuring:
    "Measuring {axis} — step {step} px, total {total} px ({strokes} strokes)",
  surveyAxisWidth: "width",
  surveyAxisHeight: "height",
  surveyDoneEdge: "Reached map edge — {total} px ({strokes} strokes).",
  surveyDoneUnsure:
    "Stopped at edge or unsure terrain — {total} px ({strokes} strokes).",
  surveyDoneStopped: "Stopped — partial {total} px ({strokes} strokes).",
  surveyDoneHotkey:
    "Stopped by F9 hotkey — partial {total} px ({strokes} strokes).",
  surveyDoneFocusLost:
    "Stopped because the game window lost focus — partial {total} px ({strokes} strokes).",
  surveyDoneCursorMoved:
    "Stopped because the mouse was moved — partial {total} px ({strokes} strokes).",
  surveyDoneWindowClosed: "Stopped because the game window closed.",
  surveyDoneError:
    "Pass stopped on error — partial {total} px ({strokes} strokes).",
  surveyZoomWarn:
    "Zoom changed compared to the survey reference frame! Restore the zoom level or re-measure.",
  surveyInvalidWarn:
    "Saved survey ({sw} × {sh}) is invalid because the game window size changed to {cw} × {ch}. Measure again.",
  surveyResultTitle: "Survey result & run plan",
  surveyDimensions: "Measured size: {w} × {h} px",
  surveyPartialTag: "partial",
  surveyPendingDim: "not measured",
  surveyGridLine:
    "Grid estimate (35% overlap): {cols} × {rows} = {keyframes} keyframes",
  surveyEtaLine: "Estimated time: {minutes} min • Disk size: {mb} MB",
  confirmInvalidateTitle: "Replace calibration and invalidate survey?",
  confirmInvalidateBody:
    "A {level} survey already exists for window size {sw} × {sh}. Saving calibration for {cw} × {ch} will mark that survey invalid.",
  confirmInvalidateProceed: "Save anyway",
  confirmInvalidateCancel: "Cancel",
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
  runMap: "تشغيل — اصنع الخريطة",
  runTitle: "صنع الخريطة",
  runHint:
    "التطبيق يروح لزاوية الخريطة العليا اليسرى، يمسحها صف صف، وبعدين يجمع الصور بخريطة. خلي اللعبة مفتوحة؛ اضغط F9 أو حرك الماوس حتى توقف.",
  runStart: "تشغيل",
  runStop: "إيقاف (F9)",
  runBack: "رجوع",
  runNeedsCalibration: "عاير {level} أولاً، وبعدين اضغط تشغيل.",
  runToCorner: "يتحرك للزاوية العليا اليسرى…",
  runCapturing: "الصف {row} — الصورة {keyframes}",
  runCapturingOf: "الصف {row} — الصورة {keyframes} من حوالي {estimate}",
  runSaving: "يحفظ الصف {row}…",
  runStitching: "يجمع {keyframes} صورة بخريطة…",
  runDone: "الخريطة جاهزة: {w} × {h} بكسل من {keyframes} صورة.",
  runDoneStopped:
    "توقف — انصنعت الخريطة من {keyframes} صورة اللي انأخذت ({w} × {h} بكسل).",
  runNothing: "توقف قبل ما ياخذ أي صورة.",
  runStitchFailed: "الصور محفوظة، بس جمعها فشل: {message}",
  runWhyHotkey: "توقف بزر F9.",
  runWhyFocusLost: "توقف لأن نافذة اللعبة فقدت التركيز.",
  runWhyCursorMoved: "توقف لأن الماوس تحرك.",
  runWhyStopped: "توقف.",
  runWhyWindowClosed: "توقف لأن نافذة اللعبة انسدت.",
  runWhyUnsure: "توقف: الخريطة ظلت تتحرك بدون ما توصل للحافة.",
  runWhyError: "توقف بسبب خطأ.",
  runFolder: "المجلد: output\\{id}",
  runOpen: "افتح بكروم",
  runContinue: "متابعة آخر تشغيل",
  runContinueInfo:
    "تشغيل متوقف جاهز للمتابعة ({id}): {keyframes} صورة (الصف {row}، العمود {col}).",
  runContinueRebuilt:
    "تم استرجاع التشغيل المتوقف ({id}): {keyframes} صورة من الملف.",
  advanced: "متقدم (أدوات اختبار)",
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
  perspectiveStatus: "المنظور ({level}): {state}",
  perspectiveMeasured: "مقاس",
  perspectiveNotMeasured: "غير مقاس",
  measurePerspective: "قياس المنظور من هذا التسجيل",
  measuringPerspective: "جارٍ قياس المنظور…",
  measuredPerspectiveResult:
    "تم قياس منظور {level} (المتوسط الجذري {rms} بكسل، الأقصى {max} بكسل).",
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
  surveyMap: "قياس الخريطة",
  surveyTitle: "قياس حجم الخريطة",
  surveyHint:
    "يبث منطقة القص مباشرة ويسحب الخريطة بالماوس لقياس العرض والارتفاع الكاملين.",
  surveyF9Hint:
    "اضغط إيقاف أو F9 بأي لحظة (ويتوقف تلقائياً إذا فقدت اللعبة التركيز أو حركت الماوس).",
  measureWidth: "قياس العرض",
  measureHeight: "قياس الارتفاع",
  stopSurvey: "إيقاف (F9)",
  surveyStarting: "جارٍ بدء القياس…",
  surveyNeedsCalibration:
    "قم بمعايرة {level} لحجم النافذة الحالي قبل بدء القياس.",
  surveyGoCalibrate: "فتح المعايرة",
  surveyPreviewWaiting: "جارٍ تشغيل البث المباشر (~5 إطارات/ث)…",
  surveyLiveSeeking:
    "التحرك نحو حافة البداية — {strokes} سحبة (خطوة {step} بكسل)",
  surveyLiveMeasuring:
    "جارٍ قياس {axis} — خطوة {step} بكسل، المجموع {total} بكسل ({strokes} سحبات)",
  surveyAxisWidth: "العرض",
  surveyAxisHeight: "الارتفاع",
  surveyDoneEdge: "وصل إلى حافة الخريطة — {total} بكسل ({strokes} سحبة).",
  surveyDoneUnsure:
    "توقف عند الحافة أو منطقة غير واضحة — {total} بكسل ({strokes} سحبة).",
  surveyDoneStopped: "تم الإيقاف — قياس جزئي {total} بكسل ({strokes} سحبة).",
  surveyDoneHotkey: "توقف بمفتاح F9 — قياس جزئي {total} بكسل ({strokes} سحبة).",
  surveyDoneFocusLost:
    "توقف لأن نافذة اللعبة فقدت التركيز — قياس جزئي {total} بكسل ({strokes} سحبة).",
  surveyDoneCursorMoved:
    "توقف بسبب تحريك الماوس يدوياً — قياس جزئي {total} بكسل ({strokes} سحبة).",
  surveyDoneWindowClosed: "توقف لأن نافذة اللعبة أُغلقت.",
  surveyDoneError:
    "توقف القياس بسبب خطأ — قياس جزئي {total} بكسل ({strokes} سحبة).",
  surveyZoomWarn:
    "تغير مستوى التكبير مقارنة بالإطار المرجعي! أعد التكبير الصحيح أو أعد القياس.",
  surveyInvalidWarn:
    "القياس المحفوظ ({sw} × {sh}) غير صالح لأن حجم نافذة اللعبة تغير إلى {cw} × {ch}. أعد القياس.",
  surveyResultTitle: "نتيجة القياس وخطة الالتقاط",
  surveyDimensions: "الحجم المقاس: {w} × {h} بكسل",
  surveyPartialTag: "جزئي",
  surveyPendingDim: "لم يُقَس بعد",
  surveyGridLine:
    "تقدير الشبكة (تداخل 35%): {cols} × {rows} = {keyframes} إطار مفتاحي",
  surveyEtaLine:
    "الوقت المتوقع: {minutes} دقيقة • الحجم على القرص: {mb} ميجابايت",
  confirmInvalidateTitle: "حفظ المعايرة وإبطال القياس السابق؟",
  confirmInvalidateBody:
    "يوجد قياس {level} محفوظ لحجم نافذة {sw} × {sh}. حفظ المعايرة لحجم {cw} × {ch} سيجعل ذلك القياس غير صالح.",
  confirmInvalidateProceed: "حفظ على كل حال",
  confirmInvalidateCancel: "إلغاء",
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
