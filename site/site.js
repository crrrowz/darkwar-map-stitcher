(function () {
  "use strict";

  const viewerEl = document.getElementById("viewer");
  const dateEl = document.getElementById("capture-date");
  const tileCountEl = document.getElementById("tile-count");
  const dimsEl = document.getElementById("map-dims");
  const tabButtons = {
    L1: document.getElementById("tab-L1"),
    L2: document.getElementById("tab-L2"),
  };
  const zoomButtons = ["btn-zoom-in", "btn-zoom-out", "btn-fit", "btn-100"].map(
    (id) => document.getElementById(id),
  );

  function showEmptyState(title, detailHtml) {
    viewerEl.innerHTML = "";
    const box = document.createElement("div");
    box.className = "empty-state";
    const h2 = document.createElement("h2");
    h2.textContent = title;
    const p = document.createElement("p");
    p.innerHTML = detailHtml;
    box.appendChild(h2);
    box.appendChild(p);
    viewerEl.appendChild(box);
    zoomButtons.forEach((btn) => {
      btn.disabled = true;
    });
  }

  function showError(msg) {
    viewerEl.innerHTML = "";
    const pre = document.createElement("div");
    pre.className = "error";
    pre.textContent = msg;
    viewerEl.appendChild(pre);
  }

  function toDziSource(layer) {
    const width = layer.size ? layer.size.width : layer.width;
    const height = layer.size ? layer.size.height : layer.height;
    return {
      Image: {
        xmlns: "http://schemas.microsoft.com/deepzoom/2008",
        Url: layer.tilesUrl || "maps/" + layer.level + "/map_files/",
        Format: layer.format || "jpg",
        Overlap: String(layer.overlap ?? 0),
        TileSize: String(layer.tileSize || 256),
        Size: {
          Width: String(width),
          Height: String(height),
        },
      },
    };
  }

  function updateMetadata(layer) {
    if (!layer) {
      dateEl.textContent = "Captured: —";
      tileCountEl.textContent = "Tiles: —";
      dimsEl.textContent = "Size: —";
      return;
    }
    const width = layer.size ? layer.size.width : layer.width;
    const height = layer.size ? layer.size.height : layer.height;
    dateEl.textContent = "Captured: " + (layer.date || "unknown");
    tileCountEl.textContent = "Tiles: " + (layer.tiles ?? 0).toLocaleString();
    dimsEl.textContent =
      layer.level + " • " + width.toLocaleString() + " × " + height.toLocaleString() + " px";
  }

  async function loadIndex() {
    const resp = await fetch("maps/index.json", { cache: "no-cache" });
    if (!resp.ok) {
      throw new Error("Failed to load maps/index.json (" + resp.status + ")");
    }
    return resp.json();
  }

  function start(index) {
    if (!window.OpenSeadragon) {
      showError("OpenSeadragon failed to load.");
      return;
    }

    const levels = (index && index.levels) || {};
    const available = ["L1", "L2"].filter((lvl) => Boolean(levels[lvl]));

    Object.entries(tabButtons).forEach(([lvl, btn]) => {
      if (!levels[lvl]) {
        btn.disabled = true;
        btn.title = lvl + " map has not been published yet";
      }
    });

    if (available.length === 0) {
      updateMetadata(null);
      showEmptyState(
        "No maps published yet",
        "Run <code>.\\scripts\\publish-map.ps1 -OutputDir &lt;capture&gt;</code> and push to publish L1 or L2 maps.",
      );
      return;
    }

    const hashLevel = window.location.hash.replace("#", "").toUpperCase();
    let activeLevel = available.includes(hashLevel) ? hashLevel : available[0];

    const osd = window.OpenSeadragon({
      element: viewerEl,
      tileSources: toDziSource(levels[activeLevel]),
      drawer: "canvas",
      showNavigationControl: false,
      crossOriginPolicy: false,
      ajaxWithCredentials: false,
      maxZoomPixelRatio: 4,
      minZoomImageRatio: 0.5,
      visibilityRatio: 0.5,
      constrainDuringPan: true,
      animationTime: 0.15,
    });

    function setActiveTab(level) {
      Object.entries(tabButtons).forEach(([lvl, btn]) => {
        btn.setAttribute("aria-pressed", String(lvl === level));
      });
    }

    function selectLevel(level) {
      if (level === activeLevel || !levels[level]) return;
      activeLevel = level;
      window.location.hash = level;
      const center = osd.viewport.getCenter(true);
      const zoom = osd.viewport.getZoom(true);
      osd.addOnceHandler("open", function () {
        osd.viewport.panTo(center, true);
        osd.viewport.zoomTo(zoom, center, true);
      });
      osd.open(toDziSource(levels[level]));
      updateMetadata(levels[level]);
      setActiveTab(level);
    }

    setActiveTab(activeLevel);
    updateMetadata(levels[activeLevel]);

    available.forEach((lvl) => {
      tabButtons[lvl].addEventListener("click", () => selectLevel(lvl));
    });

    document.getElementById("btn-zoom-in").addEventListener("click", () => {
      osd.viewport.zoomBy(1.5);
    });
    document.getElementById("btn-zoom-out").addEventListener("click", () => {
      osd.viewport.zoomBy(1 / 1.5);
    });
    document.getElementById("btn-fit").addEventListener("click", () => {
      osd.viewport.goHome();
    });
    document.getElementById("btn-100").addEventListener("click", () => {
      const tiled = osd.world.getItemAt(0);
      if (!tiled) return;
      const zoom = tiled.imageToViewportZoom(1);
      osd.viewport.zoomTo(zoom);
    });
  }

  loadIndex()
    .then(start)
    .catch((err) => showError(err && err.message ? err.message : String(err)));
})();
