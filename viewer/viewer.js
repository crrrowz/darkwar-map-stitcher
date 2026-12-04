(function () {
  "use strict";

  const viewerEl = document.getElementById("viewer");
  const dateEl = document.getElementById("capture-date");
  const tileCountEl = document.getElementById("tile-count");
  const dimsEl = document.getElementById("map-dims");
  const layerSwitchEl = document.getElementById("layer-switch");

  function showError(msg) {
    viewerEl.innerHTML = "";
    const pre = document.createElement("div");
    pre.className = "error";
    pre.textContent = msg;
    viewerEl.appendChild(pre);
  }

  async function loadConfig() {
    if (window.VIEWER_CONFIG) {
      return window.VIEWER_CONFIG;
    }
    const resp = await fetch("viewer.json");
    if (!resp.ok) {
      throw new Error("Failed to load viewer.json: " + resp.status);
    }
    return resp.json();
  }

  function toDziSource(layer) {
    return {
      Image: {
        xmlns: "http://schemas.microsoft.com/deepzoom/2008",
        Url: layer.tilesUrl,
        Format: layer.format || "jpg",
        Overlap: String(layer.overlap ?? 0),
        TileSize: String(layer.tileSize || 256),
        Size: {
          Width: String(layer.width),
          Height: String(layer.height),
        },
      },
    };
  }

  function start(config) {
    if (!window.OpenSeadragon) {
      showError("OpenSeadragon failed to load.");
      return;
    }
    const layers = Array.isArray(config.layers) ? config.layers : [];
    if (layers.length === 0) {
      showError("No map layers found in viewer configuration.");
      return;
    }

    dateEl.textContent = "Captured: " + (config.date || "unknown");
    tileCountEl.textContent = "Tiles: " + (config.tileCount ?? 0);

    let activeIndex = 0;
    const osd = window.OpenSeadragon({
      element: viewerEl,
      tileSources: toDziSource(layers[0]),
      // file:// tiles are cross-origin for WebGL (texture upload fails); canvas works offline.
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

    function updateDims(layer) {
      dimsEl.textContent =
        layer.level + " • " + layer.width + " × " + layer.height + " px";
    }

    function selectLayer(index) {
      if (index === activeIndex || !layers[index]) return;
      activeIndex = index;
      const center = osd.viewport.getCenter(true);
      const zoom = osd.viewport.getZoom(true);
      osd.addOnceHandler("open", function () {
        osd.viewport.panTo(center, true);
        osd.viewport.zoomTo(zoom, center, true);
      });
      osd.open(toDziSource(layers[index]));
      updateDims(layers[index]);
      Array.from(layerSwitchEl.querySelectorAll("button")).forEach((btn, i) => {
        btn.setAttribute("aria-pressed", String(i === index));
      });
    }

    updateDims(layers[0]);

    if (layers.length > 1) {
      layerSwitchEl.hidden = false;
      layers.forEach((layer, idx) => {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.textContent = layer.level;
        btn.setAttribute("aria-pressed", String(idx === 0));
        btn.addEventListener("click", () => selectLayer(idx));
        layerSwitchEl.appendChild(btn);
      });
    }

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

  loadConfig()
    .then(start)
    .catch((err) => showError(err && err.message ? err.message : String(err)));
})();
