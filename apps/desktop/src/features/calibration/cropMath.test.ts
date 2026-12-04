import { describe, expect, it } from "vitest";
import { dragBoxToClientRect } from "./cropMath";

describe("dragBoxToClientRect", () => {
  it("converts preview pixels to client pixels at scale 1, 2, and 3", () => {
    const start = { x: 100, y: 50 };
    const end = { x: 400, y: 250 };

    expect(
      dragBoxToClientRect(
        start,
        end,
        { width: 900, height: 979 },
        {
          width: 900,
          height: 979,
          scale: 1,
          clientSize: { width: 900, height: 979 },
        },
      ),
    ).toEqual({
      origin: { x: 100, y: 50 },
      size: { width: 300, height: 200 },
    });

    expect(
      dragBoxToClientRect(
        start,
        end,
        { width: 960, height: 540 },
        {
          width: 960,
          height: 540,
          scale: 2,
          clientSize: { width: 1920, height: 1080 },
        },
      ),
    ).toEqual({
      origin: { x: 200, y: 100 },
      size: { width: 600, height: 400 },
    });

    expect(
      dragBoxToClientRect(
        start,
        end,
        { width: 1280, height: 720 },
        {
          width: 1280,
          height: 720,
          scale: 3,
          clientSize: { width: 3840, height: 2160 },
        },
      ),
    ).toEqual({
      origin: { x: 300, y: 150 },
      size: { width: 900, height: 600 },
    });
  });

  it("maps scaled CSS display coordinates proportionally to client pixels", () => {
    const preview = {
      width: 900,
      height: 979,
      scale: 1,
      clientSize: { width: 900, height: 979 },
    };
    const res = dragBoxToClientRect(
      { x: 45, y: 100 },
      { x: 405, y: 450 },
      { width: 450, height: 489.5 },
      preview,
    );
    expect(res).toEqual({
      origin: { x: 90, y: 200 },
      size: { width: 720, height: 700 },
    });
  });

  it("produces the same rect regardless of drag direction", () => {
    const preview = {
      width: 960,
      height: 540,
      scale: 2,
      clientSize: { width: 1920, height: 1080 },
    };
    const display = { width: 480, height: 270 };
    const tlBr = dragBoxToClientRect(
      { x: 50, y: 30 },
      { x: 250, y: 180 },
      display,
      preview,
    );
    const brTl = dragBoxToClientRect(
      { x: 250, y: 180 },
      { x: 50, y: 30 },
      display,
      preview,
    );
    const trBl = dragBoxToClientRect(
      { x: 250, y: 30 },
      { x: 50, y: 180 },
      display,
      preview,
    );
    const blTr = dragBoxToClientRect(
      { x: 50, y: 180 },
      { x: 250, y: 30 },
      display,
      preview,
    );

    expect(brTl).toEqual(tlBr);
    expect(trBl).toEqual(tlBr);
    expect(blTr).toEqual(tlBr);
    expect(tlBr).toEqual({
      origin: { x: 200, y: 120 },
      size: { width: 800, height: 600 },
    });
  });

  it("clamps coordinates inside the client area", () => {
    const preview = {
      width: 900,
      height: 979,
      scale: 1,
      clientSize: { width: 900, height: 979 },
    };
    const res = dragBoxToClientRect(
      { x: -40, y: -15 },
      { x: 960, y: 1050 },
      { width: 900, height: 979 },
      preview,
    );
    expect(res).toEqual({
      origin: { x: 0, y: 0 },
      size: { width: 900, height: 979 },
    });
  });
});
