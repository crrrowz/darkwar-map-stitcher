import { useCallback, useEffect, useRef, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { useStrings } from "../../lib/i18n";
import {
  ipc,
  isCommandError,
  onRecordingFinished,
  onRecordingProgress,
  type SavedPerspective,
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
import {
  calibrationFitsWindow,
  canMeasurePerspective,
  computeGameCardButtonStates,
  type RecordingUiState,
} from "./recordingState";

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

type PerspectiveMeasure =
  | { state: "idle" }
  | { state: "measuring" }
  | { state: "measured"; saved: SavedPerspective }
  | { state: "error"; error: unknown };

interface WindowPickerProps {
  processName: string;
  showAllWindows: boolean;
  testLevel: ZoomLevel;
  onTestLevelChange: (level: ZoomLevel) => void;
  onWindowSeen: (title: string) => void;
  onCalibrate: (window: WindowInfo) => void;
  onSurvey: (window: WindowInfo, level: ZoomLevel) => void;
  onRun: (window: WindowInfo, level: ZoomLevel) => void;
}

export function WindowPicker({
  processName,
  showAllWindows,
  testLevel,
  onTestLevelChange,
  onWindowSeen,
  onCalibrate,
  onSurvey,
  onRun,
}: WindowPickerProps) {
  const { t } = useStrings();
  const [gameStatus, setGameStatus] = useState<GameStatus>({ kind: "offline" });
  const [saveTest, setSaveTest] = useState<SaveTest>({ state: "idle" });
  const [recording, setRecording] = useState<RecordingUiState>({
    state: "idle",
  });
  const [hasFittingCalibration, setHasFittingCalibration] = useState(false);
  const [perspectives, setPerspectives] = useState<
    Record<ZoomLevel, SavedPerspective | null>
  >({ L1: null, L2: null });
  const [recordedLevel, setRecordedLevel] = useState<ZoomLevel>(testLevel);
  const [perspectiveMeasure, setPerspectiveMeasure] =
    useState<PerspectiveMeasure>({ state: "idle" });
  const [debugLoad, setDebugLoad] = useState<DebugLoad>({ state: "idle" });
  const [debugSelectedId, setDebugSelectedId] = useState<string | null>(null);
  const pollerRef = useRef<GamePoller | null>(null);
  const debugSelectedRef = useRef(false);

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
  debugSelectedRef.current = debugSelected !== null;

  useEffect(() => {
    if (activeTitle) {
      onWindowSeen(activeTitle);
    }
  }, [activeTitle, onWindowSeen]);

  useEffect(() => {
    if (!activeWindow) {
      setHasFittingCalibration(false);
      return;
    }
    let active = true;
    ipc.loadCalibration(activeWindow.title, testLevel).then(
      (cal) => {
        if (!active) return;
        setHasFittingCalibration(calibrationFitsWindow(cal, activeWindow));
      },
      () => {
        if (active) setHasFittingCalibration(false);
      },
    );
    return () => {
      active = false;
    };
  }, [activeWindow, testLevel]);

  useEffect(() => {
    let active = true;
    const clientSize = activeWindow?.clientSize;
    Promise.all([
      ipc.loadPerspective("L1", clientSize),
      ipc.loadPerspective("L2", clientSize),
    ]).then(
      ([l1, l2]) => {
        if (!active) return;
        setPerspectives({ L1: l1, L2: l2 });
      },
      () => {
        if (active) setPerspectives({ L1: null, L2: null });
      },
    );
    return () => {
      active = false;
    };
  }, [activeWindow]);

  useEffect(() => {
    const offProgress = onRecordingProgress((p) => {
      setRecording({
        state: "recording",
        frames: p.frames,
        folder: p.folder,
      });
    });
    const offFinished = onRecordingFinished((done) => {
      setRecording({
        state: "finished",
        frames: done.frames,
        folder: done.folder,
        reason: done.reason,
      });
      if (done.reason === "windowClosed" && !debugSelectedRef.current) {
        pollerRef.current?.markOffline();
      }
    });
    return () => {
      offProgress();
      offFinished();
    };
  }, []);

  const actionsDisabled = debugSelected
    ? false
    : actionsDisabledForStatus(gameStatus);

  const btnStates = computeGameCardButtonStates({
    actionsDisabled,
    hasWindow: activeWindow !== null,
    hasFittingCalibration,
    savingTestFrame: saveTest.state === "saving",
    recording,
  });

  function handleSaveTestFrame() {
    if (!activeWindow) return;
    setSaveTest({ state: "saving" });
    setRecording((cur) => (cur.state === "finished" ? { state: "idle" } : cur));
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

  function handleStartRecording() {
    if (!activeWindow) return;
    setSaveTest({ state: "idle" });
    setPerspectiveMeasure({ state: "idle" });
    setRecordedLevel(testLevel);
    setRecording({ state: "starting" });
    ipc.startRecording(activeWindow.id, testLevel).then(
      ({ folder }) => {
        setRecording((cur) =>
          cur.state === "starting"
            ? { state: "recording", frames: 0, folder }
            : cur,
        );
      },
      (error: unknown) => {
        setRecording({ state: "error", error });
      },
    );
  }

  function handleStopRecording() {
    void ipc.stopRecording();
  }

  function handleMeasurePerspective() {
    if (!canMeasurePerspective(recording) || recording.state !== "finished") {
      return;
    }
    setPerspectiveMeasure({ state: "measuring" });
    ipc.fitPerspective(recording.folder, recordedLevel).then(
      (saved) => {
        setPerspectives((cur) => ({ ...cur, [saved.level]: saved }));
        setPerspectiveMeasure({ state: "measured", saved });
      },
      (error: unknown) => {
        setPerspectiveMeasure({ state: "error", error });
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
            <div className="perspective-badges">
              {(["L1", "L2"] as const).map((lvl) => (
                <span key={lvl} className="muted">
                  {t("perspectiveStatus", {
                    level: lvl,
                    state: perspectives[lvl]
                      ? t("perspectiveMeasured")
                      : t("perspectiveNotMeasured"),
                  })}
                </span>
              ))}
            </div>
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
            {recording.state === "starting" && (
              <span className="muted" role="status">
                {t("recordingStarting")}
              </span>
            )}
            {recording.state === "recording" && (
              <span className="muted" role="status">
                {t("recordingProgress", { frames: recording.frames })}
              </span>
            )}
            {recording.state === "finished" && (
              <span
                className={
                  recording.reason === "error" ||
                  recording.reason === "windowClosed"
                    ? "error-note path-note"
                    : "muted path-note"
                }
                role="status"
              >
                {t(
                  recording.reason === "capReached"
                    ? "recordingFinishedCap"
                    : recording.reason === "windowClosed"
                      ? "recordingFinishedWindowClosed"
                      : recording.reason === "error"
                        ? "recordingFinishedError"
                        : "recordingFinishedStopped",
                  {
                    frames: recording.frames,
                    folder: recording.folder,
                  },
                )}
              </span>
            )}
            {recording.state === "error" && (
              <span className="error-note" role="alert">
                {formatCommandError(recording.error, t)}
              </span>
            )}
            {perspectiveMeasure.state === "measuring" && (
              <span className="muted" role="status">
                {t("measuringPerspective")}
              </span>
            )}
            {perspectiveMeasure.state === "measured" && (
              <span className="muted" role="status">
                {t("measuredPerspectiveResult", {
                  level: perspectiveMeasure.saved.level,
                  rms: perspectiveMeasure.saved.rmsAfterPx.toFixed(2),
                  max: perspectiveMeasure.saved.maxAfterPx.toFixed(2),
                })}
              </span>
            )}
            {perspectiveMeasure.state === "error" && (
              <span className="error-note" role="alert">
                {formatCommandError(perspectiveMeasure.error, t)}
              </span>
            )}
            {(recording.state === "idle" || recording.state === "finished") &&
              saveTest.state === "saving" && (
                <span className="muted" role="status">
                  {t("savingTestFrame")}
                </span>
              )}
            {recording.state === "idle" && saveTest.state === "saved" && (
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
            {recording.state === "idle" && saveTest.state === "error" && (
              <span className="error-note" role="alert">
                {formatCommandError(saveTest.error, t)}
              </span>
            )}
            {recording.state === "idle" &&
              saveTest.state === "idle" &&
              activeWindow && (
                <span className="muted" role="status">
                  {hasFittingCalibration
                    ? t("selected", { title: activeWindow.title })
                    : t("recordNeedsCalibration", { level: testLevel })}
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
                  className={
                    testLevel === lvl
                      ? btnStates.levelSwitchDisabled
                        ? "pill active disabled"
                        : "pill active"
                      : btnStates.levelSwitchDisabled
                        ? "pill disabled"
                        : "pill"
                  }
                >
                  <input
                    type="radio"
                    name="test-frame-level"
                    value={lvl}
                    checked={testLevel === lvl}
                    disabled={btnStates.levelSwitchDisabled}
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
              disabled={btnStates.continueDisabled}
              onClick={() => activeWindow && onCalibrate(activeWindow)}
            >
              {t("continue")}
            </button>
            <button
              type="button"
              className="primary"
              disabled={btnStates.continueDisabled || !hasFittingCalibration}
              title={
                !btnStates.continueDisabled && !hasFittingCalibration
                  ? t("runNeedsCalibration", { level: testLevel })
                  : undefined
              }
              onClick={() => activeWindow && onRun(activeWindow, testLevel)}
            >
              {t("runMap")}
            </button>
          </div>
          <details
            className="advanced"
            open={btnStates.showStopButton || undefined}
          >
            <summary className="muted">{t("advanced")}</summary>
            <div className="foot-actions">
              <button
                type="button"
                disabled={btnStates.saveTestDisabled}
                onClick={handleSaveTestFrame}
              >
                {t("saveTestFrame")}
              </button>
              {btnStates.showStopButton ? (
                <button
                  type="button"
                  className="danger"
                  onClick={handleStopRecording}
                >
                  {t("stopRecording")}
                </button>
              ) : (
                <button
                  type="button"
                  disabled={btnStates.recordDisabled}
                  title={
                    !actionsDisabled && activeWindow && !hasFittingCalibration
                      ? t("recordNeedsCalibration", { level: testLevel })
                      : undefined
                  }
                  onClick={handleStartRecording}
                >
                  {t("recordFrames")}
                </button>
              )}
              {canMeasurePerspective(recording) && (
                <button
                  type="button"
                  disabled={perspectiveMeasure.state === "measuring"}
                  onClick={handleMeasurePerspective}
                >
                  {t("measurePerspective")}
                </button>
              )}
              <button
                type="button"
                disabled={btnStates.continueDisabled}
                onClick={() =>
                  activeWindow && onSurvey(activeWindow, testLevel)
                }
              >
                {t("surveyMap")}
              </button>
            </div>
          </details>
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
