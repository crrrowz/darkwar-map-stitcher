import { useCallback, useEffect, useState } from "react";
import { CalibrationScreen } from "./features/calibration/CalibrationScreen";
import { RunScreen } from "./features/run/RunScreen";
import { SurveyScreen } from "./features/survey/SurveyScreen";
import { WindowPicker } from "./features/window-picker/WindowPicker";
import { formatCommandError } from "./lib/errors";
import { useStrings } from "./lib/i18n";
import {
  backendAvailable,
  ipc,
  type WindowInfo,
  type ZoomLevel,
} from "./lib/ipc";

const DEFAULT_PROCESS_NAME = "DarkWar.exe";

export function App() {
  const { t, lang, setLang } = useStrings();
  const [calibrating, setCalibrating] = useState<WindowInfo | null>(null);
  const [surveying, setSurveying] = useState<{
    window: WindowInfo;
    level: ZoomLevel;
  } | null>(null);
  const [running, setRunning] = useState<{
    window: WindowInfo;
    level: ZoomLevel;
  } | null>(null);
  const [processName, setProcessName] = useState(DEFAULT_PROCESS_NAME);
  const [draftProcess, setDraftProcess] = useState(DEFAULT_PROCESS_NAME);
  const [testLevel, setTestLevel] = useState<ZoomLevel>("L2");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [showAllWindows, setShowAllWindows] = useState(false);
  const [settingsMsg, setSettingsMsg] = useState<{
    kind: "saved" | "error";
    text: string;
  } | null>(null);

  useEffect(() => {
    ipc.getSettings().then(
      (s) => {
        setProcessName(s.gameProcessName);
        setDraftProcess(s.gameProcessName);
        if (s.testFrameLevel) {
          setTestLevel(s.testFrameLevel);
        }
      },
      () => {
        // Keep default process name if settings file cannot be read yet.
      },
    );
  }, []);

  function handleChangeTestLevel(level: ZoomLevel) {
    setTestLevel(level);
    void ipc.saveSettings({
      gameProcessName: processName,
      testFrameLevel: level,
    });
  }

  const handleWindowSeen = useCallback((title: string) => {
    ipc.getSettings(title).then(
      (s) => {
        if (s.testFrameLevel) {
          setTestLevel(s.testFrameLevel);
        }
      },
      () => {},
    );
  }, []);

  function handleSaveSettings(e: React.FormEvent) {
    e.preventDefault();
    setSettingsMsg(null);
    ipc.saveSettings({ gameProcessName: draftProcess }).then(
      (saved) => {
        setProcessName(saved.gameProcessName);
        setDraftProcess(saved.gameProcessName);
        setSettingsMsg({
          kind: "saved",
          text: t("savedSettings", { process: saved.gameProcessName }),
        });
      },
      (err: unknown) => {
        setSettingsMsg({
          kind: "error",
          text: formatCommandError(err, t),
        });
      },
    );
  }

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">{t("appName")}</span>
        <div className="topbar-actions">
          <button
            type="button"
            className="ghost"
            aria-label={t("settings")}
            aria-expanded={settingsOpen}
            title={t("settings")}
            onClick={() => {
              setSettingsOpen((o) => !o);
              setSettingsMsg(null);
            }}
          >
            ⚙
          </button>
          <button
            type="button"
            className="ghost"
            onClick={() => setLang(lang === "en" ? "ar" : "en")}
          >
            {t("language")}
          </button>
        </div>
      </header>
      {!backendAvailable() && <p className="mock-banner">{t("mockBanner")}</p>}
      <main className="content">
        <div className="main-stack">
          {settingsOpen && (
            <section className="card settings-card" aria-label={t("settings")}>
              <form className="settings-form" onSubmit={handleSaveSettings}>
                <label className="settings-field">
                  <span className="muted">{t("gameProcessLabel")}</span>
                  <input
                    type="text"
                    value={draftProcess}
                    onChange={(e) => setDraftProcess(e.target.value)}
                  />
                </label>
                <div className="foot-actions">
                  <button type="submit" className="primary">
                    {t("saveSettings")}
                  </button>
                  <button
                    type="button"
                    className="link-btn"
                    onClick={() => setShowAllWindows((v) => !v)}
                  >
                    {showAllWindows ? t("hideAllWindows") : t("showAllWindows")}
                  </button>
                  <button type="button" onClick={() => setSettingsOpen(false)}>
                    {t("closeSettings")}
                  </button>
                </div>
              </form>
              {settingsMsg && (
                <p
                  className={
                    settingsMsg.kind === "error"
                      ? "error-note settings-msg"
                      : "muted settings-msg"
                  }
                  role="status"
                >
                  {settingsMsg.text}
                </p>
              )}
            </section>
          )}

          {running ? (
            <RunScreen
              windowInfo={running.window}
              level={running.level}
              onBack={() => setRunning(null)}
            />
          ) : calibrating ? (
            <CalibrationScreen
              windowInfo={calibrating}
              onBack={() => {
                handleWindowSeen(calibrating.title);
                setCalibrating(null);
              }}
              onSurvey={(lvl) => {
                const win = calibrating;
                setCalibrating(null);
                setSurveying({ window: win, level: lvl });
              }}
              onWindowLost={() => setCalibrating(null)}
            />
          ) : surveying ? (
            <SurveyScreen
              windowInfo={surveying.window}
              initialLevel={surveying.level}
              onBack={() => setSurveying(null)}
              onCalibrate={() => {
                const win = surveying.window;
                setSurveying(null);
                setCalibrating(win);
              }}
            />
          ) : (
            <WindowPicker
              processName={processName}
              showAllWindows={showAllWindows}
              testLevel={testLevel}
              onTestLevelChange={handleChangeTestLevel}
              onWindowSeen={handleWindowSeen}
              onCalibrate={setCalibrating}
              onSurvey={(win, lvl) => setSurveying({ window: win, level: lvl })}
              onRun={(win, lvl) => setRunning({ window: win, level: lvl })}
            />
          )}
        </div>
      </main>
    </div>
  );
}
