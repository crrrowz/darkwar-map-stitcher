import type { Point, Rect, Size } from "../../lib/ipc";

export interface PreviewBoxMeta {
  width: number;
  height: number;
  scale: number;
  clientSize: Size;
}

export interface SvgBox {
  x: number;
  y: number;
  width: number;
  height: number;
}

function clamp(v: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, v));
}

/**
 * Converts a pointer drag box in rendered display coordinates into a clamped
 * rectangle in the game window's client pixels.
 */
export function dragBoxToClientRect(
  start: Point,
  end: Point,
  displaySize: Size,
  preview: PreviewBoxMeta,
): Rect {
  if (
    displaySize.width <= 0 ||
    displaySize.height <= 0 ||
    preview.width <= 0 ||
    preview.height <= 0 ||
    preview.scale <= 0 ||
    preview.clientSize.width <= 0 ||
    preview.clientSize.height <= 0
  ) {
    return { origin: { x: 0, y: 0 }, size: { width: 0, height: 0 } };
  }

  const x0 = Math.min(start.x, end.x);
  const x1 = Math.max(start.x, end.x);
  const y0 = Math.min(start.y, end.y);
  const y1 = Math.max(start.y, end.y);

  const px0 = (x0 / displaySize.width) * preview.width;
  const px1 = (x1 / displaySize.width) * preview.width;
  const py0 = (y0 / displaySize.height) * preview.height;
  const py1 = (y1 / displaySize.height) * preview.height;

  const cx0 = clamp(
    Math.round(px0 * preview.scale),
    0,
    preview.clientSize.width,
  );
  const cx1 = clamp(
    Math.round(px1 * preview.scale),
    0,
    preview.clientSize.width,
  );
  const cy0 = clamp(
    Math.round(py0 * preview.scale),
    0,
    preview.clientSize.height,
  );
  const cy1 = clamp(
    Math.round(py1 * preview.scale),
    0,
    preview.clientSize.height,
  );

  return {
    origin: { x: cx0, y: cy0 },
    size: { width: cx1 - cx0, height: cy1 - cy0 },
  };
}

/** Converts a client-pixel crop rect into preview SVG coordinates for overlay rendering. */
export function clientRectToPreviewBox(
  crop: Rect,
  preview: Pick<PreviewBoxMeta, "scale">,
): SvgBox {
  const s = Math.max(1, preview.scale);
  return {
    x: crop.origin.x / s,
    y: crop.origin.y / s,
    width: crop.size.width / s,
    height: crop.size.height / s,
  };
}
