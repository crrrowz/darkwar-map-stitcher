import { useState } from "react";
import { CalibrationScreen } from "./features/calibration/CalibrationScreen";
import { WindowPicker } from "./features/window-picker/WindowPicker";
import { backendAvailable, type WindowInfo } from "./lib/ipc";
import { useStrings } from "./lib/i18n";

export function App() {
  const { t, lang, setLang } = useStrings();
  const [calibrating, setCalibrating] = useState<WindowInfo | null>(null);

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">{t("appName")}</span>
        <button
          type="button"
          className="ghost"
          onClick={() => setLang(lang === "en" ? "ar" : "en")}
        >
          {t("language")}
        </button>
      </header>
      {!backendAvailable() && <p className="mock-banner">{t("mockBanner")}</p>}
      <main className="content">
        {calibrating ? (
          <CalibrationScreen
            windowInfo={calibrating}
            onBack={() => setCalibrating(null)}
          />
        ) : (
          <WindowPicker onCalibrate={setCalibrating} />
        )}
      </main>
    </div>
  );
}
