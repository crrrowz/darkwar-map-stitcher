import { useCallback, useEffect, useRef, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { useStrings } from "../../lib/i18n";
import {
  ipc,
  isCommandError,
  type Point,
  type PreviewResult,
  type Rect,
  type SurveyStatus,
  type WindowInfo,
  type ZoomLevel,
} from "../../lib/ipc";
import { willCalibrationInvalidateSurvey } from "../survey/surveyState";
import { clientRectToPreviewBox, dragBoxToClientRect } from "./cropMath";

const MIN_CROP_SIDE = 64;

type PreviewState =
  | { state: "loading" }
  | { state: "ready"; preview: PreviewResult }
  | { state: "error"; error: unknown };

type SaveState =
  | { state: "idle" }
  | { state: "saving" }
  | { state: "saved"; level: ZoomLevel; crop: Rect }
  | { state: "error"; error: unknown };

interface CalibrationScreenProps {
  windowInfo: WindowInfo;
  onBack: () => void;
  onSurvey?: (level: ZoomLevel) => void;
  onWindowLost?: () => void;
}

export function CalibrationScreen({
  windowInfo,
  onBack,
  onSurvey,
  onWindowLost,
}: CalibrationScreenProps) {
  const { t } = useStrings();
  const [level, setLevel] = useState<ZoomLevel>("L2");
  const [previewState, setPreviewState] = useState<PreviewState>({
    state: "loading",
  });
  const [crop, setCrop] = useState<Rect | null>(null);
  const [saveState, setSaveState] = useState<SaveState>({ state: "idle" });
  const [invalidateConfirm, setInvalidateConfirm] =
    useState<SurveyStatus | null>(null);
  const dragStartRef = useRef<Point | null>(null);
  const svgRef = useRef<SVGSVGElement | null>(null);

  const loadPreview = useCallback(() => {
    setPreviewState({ state: "loading" });
    ipc.capturePreview(windowInfo.id).then(
      (preview) => setPreviewState({ state: "ready", preview }),
      (error: unknown) => {
        if (
          onWindowLost &&
          isCommandError(error) &&
          error.message.includes("no longer exists")
        ) {
          onWindowLost();
          return;
        }
        setPreviewState({ state: "error", error });
      },
    );
  }, [windowInfo.id, onWindowLost]);

  useEffect(() => {
    loadPreview();
  }, [loadPreview]);

  useEffect(() => {
    let active = true;
    ipc.loadCalibration(windowInfo.title, level).then(
      (saved) => {
        if (!active) return;
        if (
          saved &&
          saved.clientSize.width === windowInfo.clientSize.width &&
          saved.clientSize.height === windowInfo.clientSize.height
        ) {
          setCrop(saved.crop);
        } else {
          setCrop(null);
        }
      },
      () => {
        if (active) setCrop(null);
      },
    );
    return () => {
      active = false;
    };
  }, [
    windowInfo.title,
    windowInfo.clientSize.width,
    windowInfo.clientSize.height,
    level,
  ]);

  function pointerPoint(
    e: React.PointerEvent<SVGSVGElement>,
  ): { point: Point; width: number; height: number } | null {
    const svg = svgRef.current;
    if (!svg) return null;
    const bounds = svg.getBoundingClientRect();
    if (bounds.width <= 0 || bounds.height <= 0) return null;
    return {
      point: {
        x: e.clientX - bounds.x,
        y: e.clientY - bounds.y,
      },
      width: bounds.width,
      height: bounds.height,
    };
  }

  function handlePointerDown(e: React.PointerEvent<SVGSVGElement>) {
    if (previewState.state !== "ready") return;
    if (e.button !== 0) return;
    const hit = pointerPoint(e);
    if (!hit) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragStartRef.current = hit.point;
    setSaveState({ state: "idle" });
    setCrop(
      dragBoxToClientRect(
        hit.point,
        hit.point,
        { width: hit.width, height: hit.height },
        previewState.preview,
      ),
    );
  }

  function handlePointerMove(e: React.PointerEvent<SVGSVGElement>) {
    if (previewState.state !== "ready" || !dragStartRef.current) return;
    const hit = pointerPoint(e);
    if (!hit) return;
    setCrop(
      dragBoxToClientRect(
        dragStartRef.current,
        hit.point,
        { width: hit.width, height: hit.height },
        previewState.preview,
      ),
    );
  }

  function handlePointerEnd(e: React.PointerEvent<SVGSVGElement>) {
    if (dragStartRef.current) {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
      dragStartRef.current = null;
    }
  }

  const cropValid =
    crop !== null &&
    crop.size.width >= MIN_CROP_SIDE &&
    crop.size.height >= MIN_CROP_SIDE;

  function commitSave(savedCrop: Rect, savedLevel: ZoomLevel) {
    setSaveState({ state: "saving" });
    ipc
      .saveCalibration({
        windowId: windowInfo.id,
        level: savedLevel,
        crop: savedCrop,
      })
      .then(
        () =>
          setSaveState({
            state: "saved",
            level: savedLevel,
            crop: savedCrop,
          }),
        (error: unknown) => setSaveState({ state: "error", error }),
      );
  }

  function handleSave() {
    if (!crop || !cropValid) return;
    const savedCrop = crop;
    const savedLevel = level;
    ipc
      .getSurvey(windowInfo.title, savedLevel, windowInfo.clientSize, savedCrop)
      .then(
        (existing) => {
          if (
            willCalibrationInvalidateSurvey(existing, windowInfo.clientSize)
          ) {
            setInvalidateConfirm(existing);
            return;
          }
          commitSave(savedCrop, savedLevel);
        },
        () => {
          commitSave(savedCrop, savedLevel);
        },
      );
  }

  const preview = previewState.state === "ready" ? previewState.preview : null;
  const svgBox =
    preview && crop && (crop.size.width > 0 || crop.size.height > 0)
      ? clientRectToPreviewBox(crop, preview)
      : null;

  return (
    <section className="card card-wide" aria-labelledby="cal-title">
      <header className="card-head">
        <div>
          <h1 id="cal-title">{t("calibrateTitle")}</h1>
          <p className="muted">{t("calibrateHint")}</p>
        </div>
        <div className="foot-actions">
          <button type="button" onClick={loadPreview}>
            {t("refreshPreview")}
          </button>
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
            <label key={lv} className={level === lv ? "pill active" : "pill"}>
              <input
                type="radio"
                name="zoom-level"
                value={lv}
                checked={level === lv}
                onChange={() => {
                  setLevel(lv);
                  setSaveState({ state: "idle" });
                }}
              />
              <span>{lv === "L1" ? t("levelL1") : t("levelL2")}</span>
            </label>
          ))}
        </div>
        <div className="crop-readout muted">
          {crop
            ? t("cropReadout", {
                x: crop.origin.x,
                y: crop.origin.y,
                w: crop.size.width,
                h: crop.size.height,
              })
            : t("cropNone")}
        </div>
      </div>

      <div className="preview-area">
        {previewState.state === "loading" && (
          <p className="status" role="status">
            {t("loadingPreview")}
          </p>
        )}
        {previewState.state === "error" && (
          <p className="status error" role="alert">
            {formatCommandError(previewState.error, t)}
          </p>
        )}
        {preview && (
          <div className="preview-stage">
            <img
              className="preview-img"
              src={preview.dataUrl}
              alt={t("previewMeta", {
                title: windowInfo.title,
                w: preview.clientSize.width,
                h: preview.clientSize.height,
                scale: preview.scale,
              })}
              draggable={false}
            />
            <svg
              ref={svgRef}
              className="preview-overlay"
              viewBox={`0 0 ${preview.width} ${preview.height}`}
              preserveAspectRatio="none"
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onPointerUp={handlePointerEnd}
              onPointerCancel={handlePointerEnd}
            >
              {svgBox && (
                <>
                  <path
                    fillRule="evenodd"
                    fill="rgba(0, 0, 0, 0.45)"
                    d={`M 0 0 H ${preview.width} V ${preview.height} H 0 Z M ${svgBox.x} ${svgBox.y} H ${svgBox.x + svgBox.width} V ${svgBox.y + svgBox.height} H ${svgBox.x} Z`}
                  />
                  <rect
                    x={svgBox.x}
                    y={svgBox.y}
                    width={svgBox.width}
                    height={svgBox.height}
                    fill="none"
                    stroke="#e0a23a"
                    strokeWidth={Math.max(2, preview.width / 300)}
                  />
                </>
              )}
            </svg>
          </div>
        )}
      </div>

      <footer className="card-foot">
        <div className="foot-status">
          {saveState.state === "saving" && (
            <span className="muted" role="status">
              {t("savingCalibration")}
            </span>
          )}
          {saveState.state === "saved" && (
            <span className="muted" role="status">
              {t("savedCalibration", {
                level: saveState.level,
                w: saveState.crop.size.width,
                h: saveState.crop.size.height,
              })}
            </span>
          )}
          {saveState.state === "error" && (
            <span className="error-note" role="alert">
              {formatCommandError(saveState.error, t)}
            </span>
          )}
          {saveState.state === "idle" && (
            <span className="muted" role="status">
              {crop && !cropValid
                ? t("cropTooSmall")
                : preview
                  ? t("previewMeta", {
                      title: windowInfo.title,
                      w: preview.clientSize.width,
                      h: preview.clientSize.height,
                      scale: preview.scale,
                    })
                  : ""}
            </span>
          )}
        </div>
        <div className="foot-actions">
          <button type="button" onClick={onBack}>
            {t("back")}
          </button>
          {onSurvey && (
            <button type="button" onClick={() => onSurvey(level)}>
              {t("surveyMap")}
            </button>
          )}
          <button
            type="button"
            className="primary"
            disabled={!cropValid || saveState.state === "saving"}
            onClick={handleSave}
          >
            {t("saveCalibration")}
          </button>
        </div>
      </footer>

      {invalidateConfirm && (
        <div
          className="modal-backdrop"
          role="dialog"
          aria-modal="true"
          aria-labelledby="confirm-invalidate-title"
        >
          <div className="modal-card">
            <h2 id="confirm-invalidate-title">{t("confirmInvalidateTitle")}</h2>
            <p className="muted">
              {t("confirmInvalidateBody", {
                level,
                sw: invalidateConfirm.survey.clientSize.width,
                sh: invalidateConfirm.survey.clientSize.height,
                cw: windowInfo.clientSize.width,
                ch: windowInfo.clientSize.height,
              })}
            </p>
            <div className="foot-actions">
              <button type="button" onClick={() => setInvalidateConfirm(null)}>
                {t("confirmInvalidateCancel")}
              </button>
              <button
                type="button"
                className="danger"
                onClick={() => {
                  setInvalidateConfirm(null);
                  if (crop) commitSave(crop, level);
                }}
              >
                {t("confirmInvalidateProceed")}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
