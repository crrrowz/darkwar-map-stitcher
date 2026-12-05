import { useCallback, useEffect, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { useStrings } from "../../lib/i18n";
import {
  ipc,
  onSurveyFinished,
  onSurveyPreview,
  onSurveyProgress,
  type Calibration,
  type SurveyAxis,
  type SurveyPreview,
  type SurveyStatus,
  type WindowInfo,
  type ZoomLevel,
} from "../../lib/ipc";
import {
  computeSurveyButtonStates,
  initialSurveyUiState,
  reduceSurveyEvent,
  type SurveyUiState,
} from "./surveyState";

interface SurveyScreenProps {
  windowInfo: WindowInfo;
  initialLevel: ZoomLevel;
  onBack: () => void;
  onCalibrate: () => void;
}

export function SurveyScreen({
  windowInfo,
  initialLevel,
  onBack,
  onCalibrate,
}: SurveyScreenProps) {
  const { t } = useStrings();
  const [level, setLevel] = useState<ZoomLevel>(initialLevel);
  const [calibration, setCalibration] = useState<Calibration | null>(null);
  const [surveyStatus, setSurveyStatus] = useState<SurveyStatus | null>(null);
  const [preview, setPreview] = useState<SurveyPreview | null>(null);
  const [uiState, setUiState] = useState<SurveyUiState>(initialSurveyUiState);
  const [starting, setStarting] = useState(false);
  const [zoomWarn, setZoomWarn] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const loadCalibrationAndSurvey = useCallback(async () => {
    try {
      const cal = await ipc.loadCalibration(windowInfo.title, level);
      const fittingCal =
        cal &&
        cal.clientSize.width === windowInfo.clientSize.width &&
        cal.clientSize.height === windowInfo.clientSize.height
          ? cal
          : null;
      setCalibration(fittingCal);
      const status = await ipc.getSurvey(
        windowInfo.title,
        level,
        windowInfo.clientSize,
        fittingCal?.crop,
      );
      setSurveyStatus(status);
    } catch (err) {
      setError(err);
    }
  }, [windowInfo.title, windowInfo.clientSize, level]);

  useEffect(() => {
    void loadCalibrationAndSurvey();
  }, [loadCalibrationAndSurvey]);

  useEffect(() => {
    const offPrev = onSurveyPreview((p) => setPreview(p));
    const offProg = onSurveyProgress((p) =>
      setUiState((cur) => reduceSurveyEvent(cur, p)),
    );
    const offDone = onSurveyFinished((done) => {
      setUiState((cur) => reduceSurveyEvent(cur, done));
      setStarting(false);
      if (done.reason === "zoomChanged" || done.scaleStatus === "zoomChanged") {
        setZoomWarn(true);
      }
      void loadCalibrationAndSurvey();
      if (calibration) {
        void ipc.startSurveyPreview(windowInfo.id, level).catch(() => {});
      }
    });
    return () => {
      offPrev();
      offProg();
      offDone();
    };
  }, [calibration, level, loadCalibrationAndSurvey, windowInfo.id]);

  useEffect(() => {
    if (!calibration) {
      setPreview(null);
      return;
    }
    void ipc.startSurveyPreview(windowInfo.id, level).catch(() => {});
    return () => {
      void ipc.stopSurveyPreview().catch(() => {});
    };
  }, [calibration, level, windowInfo.id]);

  function handleStart(axis: SurveyAxis) {
    if (!calibration) return;
    setError(null);
    setZoomWarn(false);
    setStarting(true);
    ipc.startSurvey(windowInfo.id, level, axis).then(
      () => {
        setStarting(false);
        setUiState({
          kind: "running",
          axis,
          phase: "seekingEdge",
          strokes: 0,
          lastStepPx: 0,
          totalPx: 0,
          confident: true,
        });
      },
      (err: unknown) => {
        setStarting(false);
        setError(err);
      },
    );
  }

  function handleStop() {
    void ipc.stopSurvey();
  }

  const btnStates = computeSurveyButtonStates({
    hasCalibration: calibration !== null,
    uiState,
    starting,
  });

  function renderFinishedText(
    state: Extract<SurveyUiState, { kind: "finished" }>,
  ): string {
    const vars = { total: state.totalPx, strokes: state.strokes };
    switch (state.reason) {
      case "edgeReached":
        return t("surveyDoneEdge", vars);
      case "edgeReachedOrUnsure":
        return t("surveyDoneUnsure", vars);
      case "zoomChanged":
        return t("surveyZoomWarn");
      case "stopped":
        return t("surveyDoneStopped", vars);
      case "hotkey":
        return t("surveyDoneHotkey", vars);
      case "focusLost":
        return t("surveyDoneFocusLost", vars);
      case "cursorMoved":
        return t("surveyDoneCursorMoved", vars);
      case "windowClosed":
        return t("surveyDoneWindowClosed");
      case "error":
        return t("surveyDoneError", vars);
    }
  }

  const survey = surveyStatus?.survey ?? null;
  const wLabel = survey?.widthPx
    ? `${survey.widthPx}${survey.widthPartial ? ` (${t("surveyPartialTag")})` : ""}`
    : t("surveyPendingDim");
  const hLabel = survey?.heightPx
    ? `${survey.heightPx}${survey.heightPartial ? ` (${t("surveyPartialTag")})` : ""}`
    : t("surveyPendingDim");

  return (
    <section className="card card-wide" aria-labelledby="survey-title">
      <header className="card-head">
        <div>
          <h1 id="survey-title">{t("surveyTitle")}</h1>
          <p className="muted">{t("surveyHint")}</p>
        </div>
        <div className="foot-actions">
          <button type="button" onClick={onBack}>
            {t("back")}
          </button>
        </div>
      </header>

      <div className="cal-toolbar">
        <div
          className="level-group"
          role="radiogroup"
          aria-label={t("levelLabel")}
        >
          <span className="muted">{t("levelLabel")}:</span>
          {(["L1", "L2"] as const).map((lv) => (
            <label
              key={lv}
              className={
                level === lv
                  ? btnStates.levelDisabled
                    ? "pill active disabled"
                    : "pill active"
                  : btnStates.levelDisabled
                    ? "pill disabled"
                    : "pill"
              }
            >
              <input
                type="radio"
                name="survey-level"
                value={lv}
                checked={level === lv}
                disabled={btnStates.levelDisabled}
                onChange={() => {
                  setLevel(lv);
                  setUiState(initialSurveyUiState());
                  setZoomWarn(false);
                  setError(null);
                }}
              />
              <span>{lv === "L1" ? t("levelL1") : t("levelL2")}</span>
            </label>
          ))}
        </div>
        <div className="muted crop-readout">
          {windowInfo.title} — {windowInfo.clientSize.width} ×{" "}
          {windowInfo.clientSize.height}
        </div>
      </div>

      {surveyStatus && !surveyStatus.valid && (
        <p className="warn-banner" role="alert">
          {t("surveyInvalidWarn", {
            sw: surveyStatus.survey.clientSize.width,
            sh: surveyStatus.survey.clientSize.height,
            cw: windowInfo.clientSize.width,
            ch: windowInfo.clientSize.height,
          })}
        </p>
      )}

      {zoomWarn && (
        <p className="warn-banner" role="alert">
          {t("surveyZoomWarn")}
        </p>
      )}

      {!calibration && (
        <div className="warn-banner row-between" role="status">
          <span>{t("surveyNeedsCalibration", { level })}</span>
          <button type="button" className="primary" onClick={onCalibrate}>
            {t("surveyGoCalibrate")}
          </button>
        </div>
      )}

      <div className="preview-area">
        {preview ? (
          <div className="preview-stage">
            <img
              className="preview-img survey-preview-img"
              src={preview.dataUrl}
              alt={t("surveyTitle")}
              draggable={false}
            />
          </div>
        ) : calibration ? (
          <p className="status" role="status">
            {t("surveyPreviewWaiting")}
          </p>
        ) : null}
      </div>

      {survey && surveyStatus?.valid && (
        <div className="survey-result-card" aria-label={t("surveyResultTitle")}>
          <div className="survey-result-title">{t("surveyResultTitle")}</div>
          <div className="survey-result-line">
            {t("surveyDimensions", { w: wLabel, h: hLabel })}
          </div>
          {surveyStatus.grid && (
            <>
              <div className="muted">
                {t("surveyGridLine", {
                  cols: surveyStatus.grid.columns,
                  rows: surveyStatus.grid.rows,
                  keyframes: surveyStatus.grid.keyframes,
                })}
              </div>
              <div className="muted">
                {t("surveyEtaLine", {
                  minutes: surveyStatus.grid.expectedMinutes.toFixed(1),
                  mb: surveyStatus.grid.estimatedMb.toFixed(1),
                })}
              </div>
            </>
          )}
        </div>
      )}

      <footer className="card-foot">
        <div className="foot-status">
          {starting && (
            <span className="muted" role="status">
              {t("surveyStarting")}
            </span>
          )}
          {!starting && uiState.kind === "running" && (
            <span className="muted" role="status">
              {uiState.phase === "seekingEdge"
                ? t("surveyLiveSeeking", {
                    strokes: uiState.strokes,
                    step: uiState.lastStepPx,
                  })
                : t("surveyLiveMeasuring", {
                    axis:
                      uiState.axis === "width"
                        ? t("surveyAxisWidth")
                        : t("surveyAxisHeight"),
                    step: uiState.lastStepPx,
                    total: uiState.totalPx,
                    strokes: uiState.strokes,
                  })}
            </span>
          )}
          {!starting && uiState.kind === "finished" && (
            <span
              className={
                uiState.reason === "error" ||
                uiState.reason === "windowClosed" ||
                uiState.reason === "zoomChanged"
                  ? "error-note"
                  : "muted"
              }
              role="status"
            >
              {renderFinishedText(uiState)}
            </span>
          )}
          {!starting && uiState.kind === "idle" && (
            <span className="muted">{t("surveyF9Hint")}</span>
          )}
          {error !== null && (
            <p className="error-note" role="alert">
              {formatCommandError(error, t)}
            </p>
          )}
        </div>
        <div className="foot-actions">
          <button
            type="button"
            disabled={btnStates.measureDisabled}
            onClick={() => handleStart("width")}
          >
            {t("measureWidth")}
          </button>
          <button
            type="button"
            disabled={btnStates.measureDisabled}
            onClick={() => handleStart("height")}
          >
            {t("measureHeight")}
          </button>
          {btnStates.stopVisible && (
            <button type="button" className="danger" onClick={handleStop}>
              {t("stopSurvey")}
            </button>
          )}
        </div>
      </footer>
    </section>
  );
}
