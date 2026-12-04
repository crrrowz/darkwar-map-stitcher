import { useCallback, useEffect, useRef, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { useStrings } from "../../lib/i18n";
import {
  ipc,
  isCommandError,
  type TestFrameResult,
  type WindowInfo,
  type ZoomLevel,
} from "../../lib/ipc";
import {
  actionsDisabledForStatus,
  createGamePoller,
  type GamePoller,
  type GameStatus,
} from "./gameStatus";

type DebugLoad =
  | { state: "idle" }
  | { state: "loading" }
  | { state: "ready"; windows: WindowInfo[] }
  | { state: "error"; error: unknown };

type SaveTest =
  | { state: "idle" }
  | { state: "saving" }
  | { state: "saved"; result: TestFrameResult }
  | { state: "error"; error: unknown };

interface WindowPickerProps {
  processName: string;
  showAllWindows: boolean;
  testLevel: ZoomLevel;
  onTestLevelChange: (level: ZoomLevel) => void;
  onWindowSeen: (title: string) => void;
  onCalibrate: (window: WindowInfo) => void;
}

export function WindowPicker({
  processName,
  showAllWindows,
  testLevel,
  onTestLevelChange,
  onWindowSeen,
  onCalibrate,
}: WindowPickerProps) {
  const { t } = useStrings();
  const [gameStatus, setGameStatus] = useState<GameStatus>({ kind: "offline" });
  const [saveTest, setSaveTest] = useState<SaveTest>({ state: "idle" });
  const [debugLoad, setDebugLoad] = useState<DebugLoad>({ state: "idle" });
  const [debugSelectedId, setDebugSelectedId] = useState<string | null>(null);
  const pollerRef = useRef<GamePoller | null>(null);

  useEffect(() => {
    const poller = createGamePoller({
      initialProcessName: processName,
      findGame: (proc) => ipc.findGame(proc),
      onStatus: setGameStatus,
    });
    pollerRef.current = poller;
    poller.start();
    return () => {
      poller.stop();
      pollerRef.current = null;
    };
  }, [processName]);

  const refreshDebugWindows = useCallback(() => {
    setDebugLoad({ state: "loading" });
    ipc.listWindows().then(
      (windows) => setDebugLoad({ state: "ready", windows }),
      (error: unknown) => setDebugLoad({ state: "error", error }),
    );
  }, []);

  useEffect(() => {
    if (showAllWindows) {
      refreshDebugWindows();
    } else {
      setDebugLoad({ state: "idle" });
      setDebugSelectedId(null);
    }
  }, [showAllWindows, refreshDebugWindows]);

  const debugWindows = debugLoad.state === "ready" ? debugLoad.windows : [];
  const debugSelected =
    showAllWindows && debugSelectedId
      ? (debugWindows.find((w) => w.id === debugSelectedId) ?? null)
      : null;

  const gameWindow = gameStatus.kind === "online" ? gameStatus.window : null;
  const activeWindow = debugSelected ?? gameWindow;
  const activeTitle = activeWindow?.title ?? null;

  useEffect(() => {
    if (activeTitle) {
      onWindowSeen(activeTitle);
    }
  }, [activeTitle, onWindowSeen]);

  const buttonsDisabled = debugSelected
    ? false
    : actionsDisabledForStatus(gameStatus);

  function handleSaveTestFrame() {
    if (!activeWindow) return;
    setSaveTest({ state: "saving" });
    ipc.saveTestFrame(activeWindow.id, testLevel).then(
      (result) => setSaveTest({ state: "saved", result }),
      (error: unknown) => {
        setSaveTest({ state: "error", error });
        if (
          !debugSelected &&
          isCommandError(error) &&
          error.message.includes("no longer exists")
        ) {
          pollerRef.current?.markOffline(error);
        }
      },
    );
  }

  return (
    <div className="stack">
      <section className="card" aria-labelledby="game-card-title">
        <header className="card-head">
          <div className="status-block">
            <h1 id="game-card-title">{t("gameCardTitle")}</h1>
            <p className="game-status-line" role="status">
              <span
                className={
                  gameStatus.kind === "online"
                    ? "status-dot online"
                    : "status-dot offline"
                }
                aria-hidden="true"
              />
              <span>
                {gameStatus.kind === "online"
                  ? t("gameOnline", {
                      title: gameStatus.window.title,
                      w: gameStatus.window.clientSize.width,
                      h: gameStatus.window.clientSize.height,
                    })
                  : t("gameOffline")}
              </span>
            </p>
            <p className="muted">
              {gameStatus.kind === "online"
                ? t("gameOnlineHint", { process: processName })
                : t("gameOfflineHint", { process: processName })}
            </p>
          </div>
          <button
            type="button"
            className="link-btn"
            onClick={() => void pollerRef.current?.checkNow()}
          >
            {t("checkNow")}
          </button>
        </header>

        {gameStatus.kind === "offline" && gameStatus.error !== undefined && (
          <p className="status error" role="alert">
            {formatCommandError(gameStatus.error, t)}
          </p>
        )}

        <footer className="card-foot">
          <div className="foot-status">
            {saveTest.state === "saving" && (
              <span className="muted" role="status">
                {t("savingTestFrame")}
              </span>
            )}
            {saveTest.state === "saved" && (
              <span className="muted path-note" role="status">
                {saveTest.result.waitedMs !== null
                  ? t("savedTestFrameStill", {
                      w: saveTest.result.width,
                      h: saveTest.result.height,
                      ms: saveTest.result.waitedMs,
                      path: saveTest.result.path,
                    })
                  : t("savedTestFrame", {
                      w: saveTest.result.width,
                      h: saveTest.result.height,
                      path: saveTest.result.path,
                    })}
              </span>
            )}
            {saveTest.state === "error" && (
              <span className="error-note" role="alert">
                {formatCommandError(saveTest.error, t)}
              </span>
            )}
            {saveTest.state === "idle" && activeWindow && (
              <span className="muted" role="status">
                {t("selected", { title: activeWindow.title })}
              </span>
            )}
          </div>
          <div className="foot-actions">
            <div
              className="level-group"
              role="radiogroup"
              aria-label={t("testLevelLabel")}
            >
              {(["L1", "L2"] as const).map((lvl) => (
                <label
                  key={lvl}
                  className={testLevel === lvl ? "pill active" : "pill"}
                >
                  <input
                    type="radio"
                    name="test-frame-level"
                    value={lvl}
                    checked={testLevel === lvl}
                    onChange={() => onTestLevelChange(lvl)}
                  />
                  <span>
                    {lvl === "L1"
                      ? t("testLevelShortL1")
                      : t("testLevelShortL2")}
                  </span>
                </label>
              ))}
            </div>
            <button
              type="button"
              disabled={buttonsDisabled || saveTest.state === "saving"}
              onClick={handleSaveTestFrame}
            >
              {t("saveTestFrame")}
            </button>
            <button
              type="button"
              className="primary"
              disabled={buttonsDisabled || !activeWindow}
              onClick={() => activeWindow && onCalibrate(activeWindow)}
            >
              {t("continue")}
            </button>
          </div>
        </footer>
      </section>

      {showAllWindows && (
        <section className="card" aria-labelledby="pick-title">
          <header className="card-head">
            <div>
              <h1 id="pick-title">{t("pickTitle")}</h1>
              <p className="muted">{t("pickHint")}</p>
            </div>
            <button
              type="button"
              onClick={refreshDebugWindows}
              disabled={debugLoad.state === "loading"}
            >
              {t("refresh")}
            </button>
          </header>

          {debugLoad.state === "loading" && (
            <p className="status" role="status">
              {t("loading")}
            </p>
          )}
          {debugLoad.state === "error" && (
            <p className="status error" role="alert">
              {formatCommandError(debugLoad.error, t)}
            </p>
          )}
          {debugLoad.state === "ready" && debugWindows.length === 0 && (
            <p className="status">{t("empty")}</p>
          )}

          {debugWindows.length > 0 && (
            <ul
              className="window-list"
              role="radiogroup"
              aria-label={t("pickTitle")}
            >
              {debugWindows.map((w) => (
                <li key={w.id}>
                  <label
                    className={
                      w.id === debugSelectedId ? "row selected" : "row"
                    }
                  >
                    <input
                      type="radio"
                      name="window"
                      value={w.id}
                      checked={w.id === debugSelectedId}
                      onChange={() => {
                        setDebugSelectedId(w.id);
                        setSaveTest({ state: "idle" });
                      }}
                    />
                    <span className="row-main">
                      <span className="row-title">{w.title}</span>
                      <span className="muted">
                        <bdi>{w.processName}</bdi>
                      </span>
                    </span>
                    <span className="muted row-size">
                      {t("windowSize", {
                        w: w.clientSize.width,
                        h: w.clientSize.height,
                      })}
                    </span>
                  </label>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  );
}
