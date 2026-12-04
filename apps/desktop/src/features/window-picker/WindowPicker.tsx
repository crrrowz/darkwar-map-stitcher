import { useCallback, useEffect, useState } from "react";
import { formatCommandError } from "../../lib/errors";
import { ipc, type TestFrameResult, type WindowInfo } from "../../lib/ipc";
import { useStrings } from "../../lib/i18n";

type Load =
  | { state: "loading" }
  | { state: "ready"; windows: WindowInfo[] }
  | { state: "error"; error: unknown };

type SaveTest =
  | { state: "idle" }
  | { state: "saving" }
  | { state: "saved"; result: TestFrameResult }
  | { state: "error"; error: unknown };

interface WindowPickerProps {
  onCalibrate: (window: WindowInfo) => void;
}

export function WindowPicker({ onCalibrate }: WindowPickerProps) {
  const { t } = useStrings();
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [saveTest, setSaveTest] = useState<SaveTest>({ state: "idle" });

  const refresh = useCallback(() => {
    setLoad({ state: "loading" });
    setSaveTest({ state: "idle" });
    ipc.listWindows().then(
      (windows) => setLoad({ state: "ready", windows }),
      (error: unknown) => setLoad({ state: "error", error }),
    );
  }, []);

  useEffect(refresh, [refresh]);

  const windows = load.state === "ready" ? load.windows : [];
  const selected = windows.find((w) => w.id === selectedId) ?? null;

  function handleSaveTestFrame() {
    if (!selected) return;
    setSaveTest({ state: "saving" });
    ipc.saveTestFrame(selected.id).then(
      (result) => setSaveTest({ state: "saved", result }),
      (error: unknown) => setSaveTest({ state: "error", error }),
    );
  }

  return (
    <section className="card" aria-labelledby="pick-title">
      <header className="card-head">
        <div>
          <h1 id="pick-title">{t("pickTitle")}</h1>
          <p className="muted">{t("pickHint")}</p>
        </div>
        <button
          type="button"
          onClick={refresh}
          disabled={load.state === "loading"}
        >
          {t("refresh")}
        </button>
      </header>

      {load.state === "loading" && (
        <p className="status" role="status">
          {t("loading")}
        </p>
      )}
      {load.state === "error" && (
        <p className="status error" role="alert">
          {formatCommandError(load.error, t)}
        </p>
      )}
      {load.state === "ready" && windows.length === 0 && (
        <p className="status">{t("empty")}</p>
      )}

      {windows.length > 0 && (
        <ul
          className="window-list"
          role="radiogroup"
          aria-label={t("pickTitle")}
        >
          {windows.map((w) => (
            <li key={w.id}>
              <label className={w.id === selectedId ? "row selected" : "row"}>
                <input
                  type="radio"
                  name="window"
                  value={w.id}
                  checked={w.id === selectedId}
                  onChange={() => {
                    setSelectedId(w.id);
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
          {saveTest.state === "idle" && (
            <span className="muted" role="status">
              {selected ? t("selected", { title: selected.title }) : ""}
            </span>
          )}
        </div>
        <div className="foot-actions">
          <button
            type="button"
            disabled={!selected || saveTest.state === "saving"}
            onClick={handleSaveTestFrame}
          >
            {t("saveTestFrame")}
          </button>
          <button
            type="button"
            className="primary"
            disabled={!selected}
            onClick={() => selected && onCalibrate(selected)}
          >
            {t("continue")}
          </button>
        </div>
      </footer>
    </section>
  );
}
