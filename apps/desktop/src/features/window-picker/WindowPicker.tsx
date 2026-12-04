import { useCallback, useEffect, useState } from "react";
import { ipc, isCommandError, type WindowInfo } from "../../lib/ipc";
import { useStrings } from "../../lib/i18n";

type Load =
  | { state: "loading" }
  | { state: "ready"; windows: WindowInfo[] }
  | { state: "error"; error: unknown };

export function WindowPicker() {
  const { t } = useStrings();
  const [load, setLoad] = useState<Load>({ state: "loading" });
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [notice, setNotice] = useState(false);

  const refresh = useCallback(() => {
    setLoad({ state: "loading" });
    setNotice(false);
    ipc.listWindows().then(
      (windows) => setLoad({ state: "ready", windows }),
      (error: unknown) => setLoad({ state: "error", error }),
    );
  }, []);

  useEffect(refresh, [refresh]);

  const windows = load.state === "ready" ? load.windows : [];
  const selected = windows.find((w) => w.id === selectedId) ?? null;

  function errorText(error: unknown): string {
    if (isCommandError(error) && error.code === "not_implemented") {
      return t("errNotImplemented");
    }
    const message = isCommandError(error) ? error.message : String(error);
    return t("errGeneric", { message });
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
          {errorText(load.error)}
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
                    setNotice(false);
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
        <span className="muted" role="status">
          {notice
            ? t("calibrationLater")
            : selected
              ? t("selected", { title: selected.title })
              : ""}
        </span>
        <button
          type="button"
          className="primary"
          disabled={!selected}
          onClick={() => setNotice(true)}
        >
          {t("continue")}
        </button>
      </footer>
    </section>
  );
}
