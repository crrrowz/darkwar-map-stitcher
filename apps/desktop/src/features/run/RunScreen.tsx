import { useEffect, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { useStrings } from "../../lib/i18n";
import {
  ipc,
  onMapReady,
  onRunFinished,
  onRunProgress,
  onSurveyPreview,
  type ResumableRunInfo,
  type SurveyPreview,
  type WindowInfo,
  type ZoomLevel,
} from "../../lib/ipc";
import { isBusy, reduceRun, runReasonKey, type RunUi } from "./runState";

interface RunScreenProps {
  windowInfo: WindowInfo;
  level: ZoomLevel;
  onBack: () => void;
}

/** D22: one Run press makes the whole map (corner -> rows -> stitch -> open in Chrome). */
export function RunScreen({ windowInfo, level, onBack }: RunScreenProps) {
  const { t } = useStrings();
  const [ui, setUi] = useState<RunUi>({ state: "idle" });
  const [preview, setPreview] = useState<SurveyPreview | null>(null);
  const [captureId, setCaptureId] = useState<string | null>(null);
  const [resumable, setResumable] = useState<ResumableRunInfo | null>(null);
  const [openError, setOpenError] = useState<unknown>(null);

  useEffect(() => {
    let active = true;
    const refreshResumable = () => {
      ipc
        .getResumableRun(windowInfo.id, level)
        .then((info) => {
          if (active) setResumable(info);
        })
        .catch(() => {
          if (active) setResumable(null);
        });
    };
    refreshResumable();
    const offs = [
      onSurveyPreview(setPreview),
      onRunProgress((e) => setUi((u) => reduceRun(u, e))),
      onRunFinished((e) => {
        setUi((u) => reduceRun(u, e));
        refreshResumable();
      }),
      onMapReady((e) => {
        setUi((u) => reduceRun(u, e));
        refreshResumable();
      }),
    ];
    ipc.startSurveyPreview(windowInfo.id, level).catch(() => {
      // The live picture is a nice-to-have; Run still works without it.
    });
    return () => {
      active = false;
      for (const off of offs) {
        off();
      }
      void ipc.stopSurveyPreview().catch(() => {});
    };
  }, [windowInfo.id, level]);

  const busy = isBusy(ui);

  async function handleRun() {
    setUi({ state: "starting" });
    setOpenError(null);
    try {
      setCaptureId(await ipc.startCapture(windowInfo.id, level));
    } catch (error) {
      setUi({ state: "error", error });
    }
  }

  async function handleContinue() {
    if (!resumable) return;
    setUi({ state: "starting" });
    setOpenError(null);
    try {
      setCaptureId(
        await ipc.continueCapture(windowInfo.id, level, resumable.captureId),
      );
    } catch (error) {
      setUi({ state: "error", error });
    }
  }

  async function handleOpen(id: string) {
    setOpenError(null);
    try {
      await ipc.openOutput(id);
    } catch (e) {
      setOpenError(e);
    }
  }

  function statusLine(): string {
    switch (ui.state) {
      case "idle":
        return t("runHint");
      case "starting":
        return t("runToCorner");
      case "running":
        if (ui.phase === "toCorner") return t("runToCorner");
        if (ui.phase === "saving") return t("runSaving", { row: ui.row });
        return ui.estimate
          ? t("runCapturingOf", {
              row: ui.row,
              keyframes: ui.keyframes,
              estimate: ui.estimate,
            })
          : t("runCapturing", { row: ui.row, keyframes: ui.keyframes });
      case "stitching":
        return t("runStitching", { keyframes: ui.keyframes });
      case "nothing": {
        const why = runReasonKey(ui.reason);
        return `${t("runNothing")} ${why ? t(why) : ""}`.trim();
      }
      case "done": {
        if (ui.error) return t("runStitchFailed", { message: ui.error });
        const vars = { w: ui.width, h: ui.height, keyframes: ui.keyframes };
        if (ui.complete) return t("runDone", vars);
        const why = runReasonKey(ui.reason);
        return `${why ? `${t(why)} ` : ""}${t("runDoneStopped", vars)}`;
      }
      case "error":
        return formatCommandError(ui.error, t);
    }
  }

  const failed =
    ui.state === "error" || (ui.state === "done" && ui.error !== null);
  const doneId = ui.state === "done" ? ui.captureId : captureId;

  return (
    <section className="card card-wide" aria-labelledby="run-title">
      <header className="card-head">
        <div>
          <h1 id="run-title">{t("runTitle")}</h1>
          <p className="muted">
            {windowInfo.title} — {level === "L1" ? t("levelL1") : t("levelL2")}
          </p>
        </div>
        <div className="foot-actions">
          <button type="button" onClick={onBack} disabled={busy}>
            {t("runBack")}
          </button>
        </div>
      </header>

      <div className="preview-area">
        {preview && (
          <div className="preview-stage">
            <img
              className="preview-img survey-preview-img"
              src={preview.dataUrl}
              alt={t("runTitle")}
              draggable={false}
            />
          </div>
        )}
      </div>

      <footer className="card-foot">
        <div className="foot-status">
          <span className={failed ? "error-note" : "muted"} role="status">
            {statusLine()}
          </span>
          {((ui.state === "done" && !ui.complete && ui.detail) ||
            (ui.state === "nothing" && ui.detail)) && (
            <span className="muted path-note">
              <bdi>{ui.detail}</bdi>
            </span>
          )}
          {!busy && resumable && (
            <span className="muted path-note">
              <bdi>
                {resumable.rebuiltFromManifest
                  ? t("runContinueRebuilt", {
                      id: resumable.captureId,
                      keyframes: resumable.keyframes,
                    })
                  : t("runContinueInfo", {
                      id: resumable.captureId,
                      keyframes: resumable.keyframes,
                      row: resumable.currentRow + 1,
                      col: resumable.nextCol,
                    })}
              </bdi>
            </span>
          )}
          {ui.state === "done" && doneId && (
            <span className="muted path-note">
              <bdi>{t("runFolder", { id: doneId })}</bdi>
            </span>
          )}
          {openError !== null && (
            <span className="error-note" role="alert">
              {formatCommandError(openError, t)}
            </span>
          )}
        </div>
        <div className="foot-actions">
          {ui.state === "done" && !ui.error && (
            <button
              type="button"
              className="primary"
              onClick={() => void handleOpen(ui.captureId)}
            >
              {t("runOpen")}
            </button>
          )}
          {busy ? (
            <button
              type="button"
              className="danger"
              onClick={() => void ipc.stopCapture()}
            >
              {t("runStop")}
            </button>
          ) : (
            <>
              {resumable && (
                <button
                  type="button"
                  className={ui.state === "done" ? undefined : "primary"}
                  onClick={() => void handleContinue()}
                >
                  {t("runContinue")}
                </button>
              )}
              <button
                type="button"
                className={
                  ui.state === "done" || resumable ? undefined : "primary"
                }
                onClick={() => void handleRun()}
              >
                {t("runStart")}
              </button>
            </>
          )}
        </div>
      </footer>
    </section>
  );
}
