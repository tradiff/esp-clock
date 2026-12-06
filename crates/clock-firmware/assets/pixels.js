"use strict";

const PIXEL_SEGMENTS = ["a", "b", "c", "d", "e", "f", "g"];
const PIXEL_DIGIT_XS = [0, 50, 136, 186];
const PIXEL_COLON_YS = [21, 45];
const PIXEL_ENDPOINTS = [[5, 2, 31, 2], [33.5, 5, 33.5, 31], [33.5, 35, 33.5, 61], [5, 64, 31, 64], [2.5, 35, 2.5, 61], [2.5, 5, 2.5, 31], [5, 33, 31, 33]];

function displayPixels(strip) {
  const pixels = [];
  const limit = Math.max(1, Math.min(512, strip?.pixel_count || 512));
  for (let group = 0; group < 30; group++) {
    const colon = group >= 28;
    const dot = colon ? group - 28 : 0;
    const digit = Math.floor(group / 7);
    const ranges = (colon ? strip?.colon?.[dot] : strip?.digits?.[digit]?.[PIXEL_SEGMENTS[group % 7]]) || [];
    const lanes = Math.max(1, ranges.length);
    for (let lane = 0; lane < lanes; lane++) {
      const range = ranges[lane];
      const valid = range && Number.isInteger(range.start) && Number.isInteger(range.end) &&
        range.start >= 0 && range.start < limit && range.end >= 0 && range.end < limit;
      const count = valid ? Math.abs(range.end - range.start) + 1 : 4;
      const [x1, y1, x2, y2] = colon
        ? [111, PIXEL_COLON_YS[dot] - 9, 111, PIXEL_COLON_YS[dot] + 9]
        : PIXEL_ENDPOINTS[group % 7];
      const dx = colon ? 0 : PIXEL_DIGIT_XS[digit];
      const horizontal = y1 === y2;
      const lanePitch = (colon ? 10 : 9) / lanes;
      const shift = (lane - (lanes - 1) / 2) * lanePitch;
      const alongPitch = Math.hypot(x2 - x1, y2 - y1) / count;
      const alongSize = alongPitch - Math.min(0.3, alongPitch * 0.1);
      const laneSize = lanePitch - Math.min(0.3, lanePitch * 0.1);
      for (let step = 0; step < count; step++) {
        const t = (step + 0.5) / count;
        const x = dx + x1 + (x2 - x1) * t;
        const y = y1 + (y2 - y1) * t;
        pixels.push({
          group, range: lane, dot,
          index: valid ? (range.start > range.end ? range.start - step : range.start + step) : null,
          cx: 16 + x + (horizontal ? 0 : shift),
          cy: 4 + y + (horizontal ? shift : 0),
          width: horizontal ? alongSize : laneSize,
          height: horizontal ? laneSize : alongSize,
          x: Math.round(x / 222 * 65535),
          y: Math.round((colon ? PIXEL_COLON_YS[dot] : y) / 66 * 65535),
          position: Math.round(t * 65535)
        });
      }
    }
  }
  return pixels;
}

function createDisplayPixel(info, className) {
  const pixel = document.createElementNS(SVG_NS, "rect");
  for (const [attr, value] of Object.entries({
    x: info.cx - info.width / 2, y: info.cy - info.height / 2,
    width: info.width, height: info.height, rx: 0.2, class: className,
    "data-group": info.group, "data-range": info.range, "data-index": info.index ?? "",
    "data-gx": info.x, "data-gy": info.y, "data-position": info.position
  })) pixel.setAttribute(attr, String(value));
  if (info.group >= 28) {
    pixel.setAttribute("data-colon", String(info.dot));
  } else {
    pixel.setAttribute("data-digit", String(Math.floor(info.group / 7)));
    pixel.setAttribute("data-seg", String(info.group % 7));
  }
  return pixel;
}
