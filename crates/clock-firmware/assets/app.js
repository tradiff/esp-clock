"use strict";

const $ = id => document.getElementById(id);
const SVG_NS = "http://www.w3.org/2000/svg";

// Seven-segment bitmasks matching crates/clock-core/src/render.rs (a..g = bits 0..6)
const DIGIT_MASKS = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];
// Per-numeral chase segment order matching crates/clock-core/src/animation/digit_chase.rs
// Segments: 0=A, 1=B, 2=C, 3=D, 4=E, 5=F, 6=G
const CHASE_PATHS = {
  0: [[0, false], [1, false], [2, false], [3, true], [4, true], [5, true]],
  1: [[1, false], [2, false]],
  2: [[0, false], [1, false], [6, true], [4, false], [3, false]],
  3: [[0, false], [1, false], [6, true], [2, false], [3, true]],
  4: [[5, false], [6, false], [1, false], [2, false]],
  5: [[0, true], [5, false], [6, false], [2, false], [3, true]],
  6: [[0, true], [5, false], [4, false], [3, false], [2, true], [6, true]],
  7: [[0, false], [1, false], [2, false]],
  8: [[0, false], [1, false], [6, true], [4, false], [3, false], [2, true], [6, true], [5, true]],
  9: [[3, false], [2, true], [1, true], [0, true], [5, false], [6, false]],
  hyphen: [[6, false]]
};

let config = null;
let animationCatalog = [];
let gradientPalettes = [];
let renderedFormAnimId = null;
const gradientControls = new Map();
const colorListControls = new Map();
let lastStatus = null;
let lastConfigEpoch = null;
let refreshing = null;
let toastTimer = null;
let offlineError = null;
let rebootWatch = false;
let activeTab = "control";
let editingRuleMinute = null;
let editingPreset = null;
let lastSentLive = null;
let savingPreset = false;

// Coalescing immediate live-control state
let liveDebounceTimer = null;
let liveInFlight = false;
let liveQueuedPayload = null;
let liveDirtyUntil = 0;

// Preview animation loop state
let previewRaf = null;
let previewLastTs = null;
let previewPhase = 0;
let previewAnimId = null;
let previewStripKey;
let previewColonSteps = 0;

function brightnessText(level) {
  return Number.isInteger(level) && level >= 1 && level <= 100 ? String(level) : "—";
}

function setHidden(el, hidden) {
  if (el) el.hidden = hidden;
}

function makeEl(tag, className, text) {
  const el = document.createElement(tag);
  if (className) el.className = className;
  if (text !== undefined) el.textContent = text;
  return el;
}

function notice(text, tone = "ok") {
  const target = $("notice");
  if (target) {
    target.textContent = text;
    target.setAttribute("role", tone === "error" ? "alert" : "status");
    target.setAttribute("aria-live", tone === "error" ? "assertive" : "polite");
  }
  const toast = $("toast");
  if (toast) {
    toast.dataset.tone = tone;
    toast.hidden = !text;
    if (toastTimer) clearTimeout(toastTimer);
    if (text && tone === "ok") {
      toastTimer = setTimeout(() => { toast.hidden = true; }, 4000);
    }
  }
}

function setLiveError(message) {
  const el = $("liveError");
  if (!el) return;
  el.textContent = message || "";
  el.hidden = !message;
}

async function api(path, method = "GET", data) {
  const options = { method };
  if (data !== undefined) {
    options.headers = { "Content-Type": "application/json" };
    options.body = JSON.stringify(data);
  }
  const response = await fetch(path, options);
  const value = await response.json();
  if (!response.ok) throw Error(value.error || "Request failed");
  return value;
}

async function action(fn, { trigger = null, successText = "Saved" } = {}) {
  const wasDisabled = trigger ? trigger.disabled : false;
  if (trigger) trigger.disabled = true;
  try {
    await fn();
    notice(successText, "ok");
    await refresh(true);
    return true;
  } catch (error) {
    notice(error.message, "error");
    return false;
  } finally {
    if (trigger) trigger.disabled = wasDisabled;
  }
}

function isLiveBusy() {
  return liveInFlight || liveDebounceTimer !== null || liveQueuedPayload !== null || Date.now() < liveDirtyUntil;
}

function findAnimationDef(id) {
  return animationCatalog.find(a => a.id === id) || null;
}

function defaultAnimationConfig(def) {
  const params = {};
  for (const p of def.params || []) params[p.key] = p.default;
  return { id: def.id, speed: 50, params };
}

function startupAnimation() {
  const def = findAnimationDef("wipe");
  if (!def) return null;
  const animation = defaultAnimationConfig(def);
  animation.params.spread = 100;
  return animation;
}

function firstColorParam(animation) {
  if (!animation || !animation.params) return null;
  const def = findAnimationDef(animation.id);
  if (def) {
    const colorParam = def.params.find(p => p.type === "color");
    return colorParam ? animation.params[colorParam.key] || null : null;
  }
  for (const val of Object.values(animation.params)) {
    if (typeof val === "string" && /^#[0-9a-fA-F]{6}$/.test(val)) return val;
  }
  return null;
}

function animationText(animation) {
  if (!animation) return "Startup";
  const def = findAnimationDef(animation.id);
  const label = def ? def.name : animation.id;
  const params = animation.params || {};
  const values = def
    ? def.params.map(p => {
      const value = params[p.key];
      if (p.type === "gradient") return gradientPalettes.find(palette => palette.id === value?.palette)?.name ||
        (validGradient(value) ? `${gradientStops(value).length} colors` : null);
      if (p.type === "color_list") return value ? `${value.length} colors` : null;
      return p.type === "enum" ? p.options.find(option => option.value === value)?.label ?? value : value;
    }).filter(v => v !== undefined).join(", ")
    : Object.values(params).join(", ");
  return values ? `${label} · speed ${animation.speed} · ${values}` : `${label} · speed ${animation.speed}`;
}

function parseHexColor(raw) {
  const trimmed = String(raw || "").trim();
  const hex = trimmed.startsWith("#") ? trimmed : `#${trimmed}`;
  if (!/^#[0-9a-fA-F]{6}$/.test(hex)) throw Error("Enter a #RRGGBB color");
  return hex.toUpperCase();
}

function normalizeHexColor(raw) {
  const value = parseHexColor(raw);
  const channels = [1, 3, 5].map(offset => parseInt(value.slice(offset, offset + 2), 16));
  const maximum = Math.max(...channels);
  if (!maximum) return "#FFFFFF";
  return `#${channels.map(c => Math.round(c * 255 / maximum).toString(16).padStart(2, "0")).join("")}`.toUpperCase();
}

let colorTarget = null;
let colorPickerOnChange = null;

function colorFromHueSaturation(hue, saturation) {
  const chroma = saturation / 100;
  const x = chroma * (1 - Math.abs((hue / 60) % 2 - 1));
  const channels = hue < 60 ? [chroma, x, 0] : hue < 120 ? [x, chroma, 0]
    : hue < 180 ? [0, chroma, x] : hue < 240 ? [0, x, chroma]
    : hue < 300 ? [x, 0, chroma] : [chroma, 0, x];
  return rgbToHex(...channels.map(c => (c + 1 - chroma) * 255)).toUpperCase();
}

function setColorPicker(hex, syncControls = true) {
  if (syncControls) {
    const [r, g, b] = hexToRgb(hex).map(c => c / 255);
    const max = Math.max(r, g, b);
    const delta = max - Math.min(r, g, b);
    if (delta) {
      const h = max === r ? ((g - b) / delta + 6) % 6
        : max === g ? (b - r) / delta + 2 : (r - g) / delta + 4;
      $("colorHue").value = Math.round(h * 60) % 360;
    }
    $("colorSaturation").value = Math.round(delta / max * 100);
  }
  $("colorHex").value = hex;
  $("colorPreview").style.setProperty("--swatch", hex);
  $("colorPreviewValue").textContent = hex;
  $("colorHueValue").textContent = `${$("colorHue").value}°`;
  $("colorSaturationValue").textContent = `${$("colorSaturation").value}%`;
  $("colorSaturation").style.setProperty("--hue", colorFromHueSaturation(Number($("colorHue").value), 100));
  setHidden($("colorError"), true);
}

function openColorDialog(input, dot, value, label) {
  colorTarget = { input, dot, value };
  colorPickerOnChange = null;
  $("colorPickerHome").append($("colorPicker"));
  $("colorTitle").textContent = `Choose ${label.toLowerCase()}`;
  setColorPicker(normalizeHexColor(input.value));
  $("colorDialog").showModal();
}

function readColorHex() {
  try {
    setColorPicker(normalizeHexColor($("colorHex").value));
    return true;
  } catch (error) {
    $("colorError").textContent = error.message;
    setHidden($("colorError"), false);
    return false;
  }
}

function hexToRgb(hex) {
  return [
    parseInt(hex.slice(1, 3), 16),
    parseInt(hex.slice(3, 5), 16),
    parseInt(hex.slice(5, 7), 16)
  ];
}

function rgbToHex(r, g, b) {
  return `#${[r, g, b].map(c => Math.max(0, Math.min(255, Math.round(c))).toString(16).padStart(2, "0")).join("")}`;
}

function gammaCorrectColor(hex, gammaTenths) {
  const gamma = gammaTenths / 10;
  return rgbToHex(...hexToRgb(hex).map(channel => Math.round((channel / 255) ** gamma * 255)));
}

function blendNormalizedRgb(a, b, t) {
  if (t <= 0) return a;
  if (t >= 1) return b;
  const r = a[0] + (b[0] - a[0]) * t;
  const g = a[1] + (b[1] - a[1]) * t;
  const bl = a[2] + (b[2] - a[2]) * t;
  const m = Math.max(r, g, bl);
  if (m <= 0) return [255, 255, 255];
  return [(r * 255) / m, (g * 255) / m, (bl * 255) / m];
}

function validAnimationColor(color) {
  return typeof color === "string" && /^#[0-9a-f]{6}$/i.test(color) &&
    Math.max(...hexToRgb(color)) === 255;
}

function gradientStops(gradient, palettes = gradientPalettes) {
  if (!gradient || typeof gradient !== "object" || Object.keys(gradient).length !== 1) return undefined;
  return gradient.palette !== undefined
    ? palettes.find(palette => palette.id === gradient.palette)?.gradient.stops
    : gradient.stops;
}

function validGradient(gradient, palettes = gradientPalettes) {
  const stops = gradientStops(gradient, palettes);
  if (!Array.isArray(stops) || stops.length < 2 || stops.length > 7) return false;
  if (stops[0]?.position === 0 && stops.at(-1)?.position === 100) return false;
  return stops.every((stop, i) => stop && Number.isInteger(stop.position) &&
    stop.position >= 0 && stop.position <= 100 && (!i || stops[i - 1].position < stop.position) &&
    validAnimationColor(stop.color));
}

function gradientRgb(gradient, position) {
  const stops = gradientStops(gradient);
  const at = ((Math.floor(position) % 1536) + 1536) % 1536 * 100;
  let next = stops.findIndex(stop => stop.position * 1536 > at);
  if (next < 0) next = 0;
  const prev = (next + stops.length - 1) % stops.length;
  const start = stops[prev].position * 1536;
  const end = stops[next].position * 1536 + (next === 0 ? 100 * 1536 : 0);
  const current = at < start ? at + 100 * 1536 : at;
  const t = Math.floor((current - start) * 65535 / (end - start)) / 65535;
  // Match the firmware's integer blend before normalization.
  const a = hexToRgb(stops[prev].color), b = hexToRgb(stops[next].color);
  const mixed = a.map((channel, i) => Math.floor((channel * (1 - t) + b[i] * t) + 0.5));
  const max = Math.max(...mixed);
  return mixed.map(channel => Math.floor((channel * 255 + Math.floor(max / 2)) / max));
}

function gradientBackground(stops) {
  const colors = Array.from({ length: 129 }, (_, i) =>
    `${rgbToHex(...gradientRgb({ stops }, i * 12))} ${i * 100 / 128}%`);
  return `linear-gradient(to right, ${colors.join(",")})`;
}

function animationSwatch(animation) {
  const def = findAnimationDef(animation?.id);
  const gradientKey = def?.params.find(param => param.type === "gradient")?.key;
  const gradient = animation?.params?.[gradientKey];
  if (validGradient(gradient)) return gradientBackground(gradientStops(gradient));
  return firstColorParam(animation);
}

function paintGradientSummary(control) {
  const palette = matchingGradientPalette(control.stops);
  control.paletteName.textContent = palette?.name || "";
  setHidden(control.paletteName, !palette);
  control.preview.style.background = gradientBackground(control.stops);
}

let gradientDraft = null;

function matchingGradientPalette(stops) {
  return gradientPalettes.find(palette => palette.gradient.stops.length === stops.length &&
    palette.gradient.stops.every((stop, i) => stop.position === stops[i].position &&
      stop.color.toUpperCase() === stops[i].color.toUpperCase()));
}

function openGradientDialog(control) {
  const stops = control.stops.map(stop => ({ ...stop }));
  gradientDraft = { control, stops, selected: stops[0] };
  $("gradientPickerHome").append($("colorPicker"));
  colorPickerOnChange = color => {
    gradientDraft.selected.color = color;
    paintGradientEditor();
  };
  const palettes = $("gradientPalettes");
  palettes.replaceChildren();
  for (const palette of gradientPalettes) {
    const button = makeEl("button", "gradient-palette");
    button.type = "button";
    button.tabIndex = -1;
    button.setAttribute("role", "option");
    button.dataset.paletteId = palette.id;
    const swatch = makeEl("span", "gradient-palette-swatch");
    swatch.style.background = gradientBackground(palette.gradient.stops);
    button.append(makeEl("span", "", palette.name), swatch, makeEl("span", "gradient-palette-check"));
    button.onclick = () => {
      gradientDraft.stops = palette.gradient.stops.map(stop => ({ ...stop }));
      drawGradientStops();
      selectGradientStop(gradientDraft.stops[0]);
      palettes.hidePopover();
      $("gradientPalette").focus({ preventScroll: true });
    };
    palettes.append(button);
  }
  drawGradientStops();
  selectGradientStop(stops[0]);
  $("gradientDialog").showModal();
  $("gradientTrack").children[0].focus({ preventScroll: true });
}

function selectGradientStop(stop) {
  gradientDraft.selected = stop;
  setColorPicker(stop.color);
  paintGradientEditor();
}

function paintGradientEditor() {
  const { stops, selected } = gradientDraft;
  const ordered = [...stops].sort((a, b) => a.position - b.position);
  const palette = matchingGradientPalette(ordered);
  const background = gradientBackground(ordered);
  $("gradientPaletteName").textContent = palette?.name || "Custom";
  $("gradientPalette").setAttribute("aria-label", `Palette: ${palette?.name || "Custom"}`);
  $("gradientPaletteSwatch").style.background = background;
  for (const button of $("gradientPalettes").children) {
    button.setAttribute("aria-selected", String(button.dataset.paletteId === palette?.id));
  }
  $("gradientTrack").style.background = background;
  $("gradientSelectedSwatch").style.setProperty("--swatch", selected.color);
  $("gradientSelectedLabel").textContent = `Color ${ordered.indexOf(selected) + 1}`;
  $("gradientPosition").value = selected.position;
  $("gradientAdd").disabled = stops.length >= 7;
  $("gradientRemove").disabled = stops.length <= 2;
  for (const button of $("gradientTrack").children) {
    const stop = button.gradientStop;
    button.style.left = `${stop.position}%`;
    button.style.setProperty("--stop", stop.color);
    button.setAttribute("aria-pressed", String(stop === selected));
    button.setAttribute("aria-label", `Color ${ordered.indexOf(stop) + 1}, ${stop.color}, position ${stop.position}%`);
  }
}

function moveGradientStop(stop, position) {
  position = Math.max(0, Math.min(100, Math.round(position)));
  if (gradientDraft.stops.some(other => other !== stop && other.position % 100 === position % 100)) return false;
  stop.position = position;
  paintGradientEditor();
  return true;
}

function drawGradientStops() {
  const track = $("gradientTrack");
  track.replaceChildren();
  for (const stop of gradientDraft.stops) {
    const button = makeEl("button", "gradient-stop");
    button.type = "button";
    button.gradientStop = stop;
    button.onpointerdown = event => {
      event.preventDefault();
      selectGradientStop(stop);
      button.focus();
      button.setPointerCapture(event.pointerId);
      button.onpointermove = e => {
        const box = track.getBoundingClientRect();
        moveGradientStop(stop, (e.clientX - box.left) / box.width * 100);
      };
      button.onpointerup = button.onpointercancel = () => { button.onpointermove = null; };
    };
    button.onclick = () => selectGradientStop(stop);
    button.onkeydown = event => {
      if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
      event.preventDefault();
      selectGradientStop(stop);
      const direction = event.key === "ArrowLeft" ? -1 : 1;
      let position = event.key === "Home" ? 0 : event.key === "End" ? 100 : stop.position + direction * (event.shiftKey ? 10 : 1);
      while (position >= 0 && position <= 100 && !moveGradientStop(stop, position)) position += direction;
    };
    track.append(button);
  }
}

// Client-side preview renderers mirroring crates/clock-core/src/animation/*.rs
const PREVIEW_RENDERERS = {
  solid(animation) {
    const color = animation.params?.color || "#FF0000";
    return () => color;
  },
  wipe(animation, phase) {
    const basePosition = Math.floor(phase / 250) % 1536;
    const spread = Number(animation.params?.spread || 0);
    const dir = Number(animation.params?.direction || 0);
    const gradient = animation.params?.gradient;
    return item => {
      const axis = dir === 0 ? item.x : dir === 1 ? 65535 - item.x : dir === 2 ? 65535 - item.y : item.y;
      const offset = Math.floor((axis * spread * 1536) / (65535 * 100)) % 1536;
      const [r, g, b] = gradientRgb(gradient, basePosition + 1536 - offset);
      return rgbToHex(r, g, b);
    };
  },
  color_loop(animation, phase) {
    const [r, g, b] = gradientRgb(animation.params?.gradient, Math.floor(phase / 250) % 1536);
    const color = rgbToHex(r, g, b);
    return () => color;
  },
  orbit(animation, phase) {
    const phaseOffset = Math.floor(phase / 592) % 1536;
    const offset = animation.params?.direction === 1 ? (1536 - phaseOffset) % 1536 : phaseOffset;
    return item => {
      const x = (item.x - 32767.5) * 2.3;
      const y = item.y - 32767.5;
      const angle = ((Math.atan2(y, x) / (2 * Math.PI)) + 1) % 1;
      return rgbToHex(...gradientRgb(animation.params?.gradient, Math.floor(angle * 1536) + offset));
    };
  },
  ripple(animation, phase) {
    const time = phase / 50000;
    return item => {
      const x = item.x / 65535, y = item.y / 65535;
      const first = Math.hypot((x - .2) * 2, y - .25);
      const second = Math.hypot((x - .8) * 2, y - .75);
      const wave = Math.sin(first * 9 - time) * Math.cos(second * 7 - time * .7);
      return rgbToHex(...gradientRgb(animation.params.gradient, Math.floor((wave + 1) * .5 * 1535)));
    };
  },
  signal_bloom(animation, phase) {
    const span = 360000;
    const colors = animation.params.pulse_colors;
    const pulse = hexToRgb(colors[Math.floor(phase / span) % colors.length]);
    const base = hexToRgb(animation.params.base_color);
    const radius = (phase % span) / span * 1.8;
    return item => {
      const distance = Math.hypot((item.x / 65535 - .5) * 2.2, item.y / 65535 - .5);
      const intensity = Math.exp(-18 * (radius - distance) ** 2);
      return rgbToHex(...blendNormalizedRgb(base, pulse, intensity));
    };
  },
  digit_chase(animation, phase, glyphs, colonOn, colonSteps) {
    const base = hexToRgb(animation.params?.base_color || "#0044FF");
    const chase = hexToRgb(animation.params?.chase_color || "#FF0000");
    const baseHex = rgbToHex(base[0], base[1], base[2]);
    const offsets = [0, 0, 0, 0];
    let totalSteps = 0;
    let colonOffset = 0;
    for (let d = 0; d < 4; d++) {
      if (d === 2) {
        colonOffset = totalSteps;
        if (colonOn) totalSteps += colonSteps;
      }
      offsets[d] = totalSteps;
      const p = CHASE_PATHS[glyphs[d]];
      if (p) totalSteps += p.length;
    }
    if (!totalSteps) return () => baseHex;
    const stepSpan = 18000;
    const segUnits = 65536;
    const totalSpan = totalSteps * segUnits;
    const loopSpan = totalSteps * stepSpan;
    const head = ((phase % loopSpan) * segUnits) / stepSpan;
    const tailSpan = Math.min(
      Math.max(1, totalSpan - 1),
      Math.max(1, (Number(animation.params?.tail || 30) * segUnits * 5) / 100)
    );
    const intensity = pos => {
      const behind = (head + totalSpan - pos) % totalSpan;
      return behind >= tailSpan ? 0 : (tailSpan - behind) / tailSpan;
    };
    return item => {
      if (item.colonDot !== undefined) {
        const pos = (colonOffset + item.colonDot + 0.5) * segUnits;
        const [r, g, bl] = blendNormalizedRgb(base, chase, intensity(pos));
        return rgbToHex(r, g, bl);
      }
      const path = CHASE_PATHS[glyphs[item.digit]];
      if (!path) return baseHex;
      let strength = 0;
      for (let step = 0; step < path.length; step++) {
        const [segment, reversed] = path[step];
        if (segment !== item.seg) continue;
        const local = reversed ? 65535 - item.position : item.position;
        const pos = (offsets[item.digit] + step) * segUnits + local;
        strength = Math.max(strength, intensity(pos));
      }
      const [r, g, bl] = blendNormalizedRgb(base, chase, strength);
      return rgbToHex(r, g, bl);
    };
  }
};

function wireRangeSlider({ range, number, valueText }) {
  if (!range || !number) return null;
  range.dataset.liveControl = "1";
  number.dataset.liveControl = "1";

  const updateAria = val => {
    range.setAttribute("aria-valuetext", valueText(val, range.min, range.max));
  };

  range.oninput = () => {
    number.value = range.value;
    updateAria(range.value);
    return scheduleLiveSend(90);
  };
  range.onchange = () => {
    number.value = range.value;
    updateAria(range.value);
    return sendLiveNow({ strict: true });
  };
  number.oninput = () => {
    range.value = number.value;
    updateAria(number.value);
    return scheduleLiveSend(120);
  };
  number.onchange = () => {
    range.value = number.value;
    updateAria(number.value);
    return sendLiveNow({ strict: true });
  };

  return {
    setValue(val) {
      number.value = val;
      range.value = val;
      updateAria(val);
    }
  };
}

function buildRangeField({ rangeId, numberId, label, min, max, value }) {
  const row = makeEl("div", "param-row");
  const mainLabel = makeEl("label", "", `${label} (${min}–${max})`);
  mainLabel.htmlFor = rangeId;

  const sliderRow = makeEl("div", "slider-row");

  const range = makeEl("input");
  range.id = rangeId;
  range.type = "range";
  range.min = String(min);
  range.max = String(max);
  range.value = String(value);

  const numLabel = makeEl("label", "sr-only", `${label} value`);
  numLabel.htmlFor = numberId;

  const number = makeEl("input", "num-input");
  number.id = numberId;
  number.type = "number";
  number.min = String(min);
  number.max = String(max);
  number.inputMode = "numeric";
  number.value = String(value);

  wireRangeSlider({
    range,
    number,
    valueText: (val, lo, hi) => `${val} (${lo}–${hi})`
  });

  sliderRow.append(range, numLabel, number);
  row.append(mainLabel, sliderRow);
  return row;
}

let brightnessControl = null;
let speedControl = null;
const enumControls = new Map();

function paramInputId(key) {
  return `param_${key}`;
}

function renderAnimationOptions() {
  const select = $("animationId");
  if (!select || !animationCatalog.length) return;
  const options = animationCatalog.map(a => [a.name, a.id]);
  const initial = lastStatus?.animation?.id || config?.default_animation?.id || animationCatalog[0].id;
  replaceOptions(select, options, initial);
}

function renderParamFields(def, values) {
  const wrap = $("animationParamsWrap");
  const container = $("animationParams");
  if (!container) return;
  container.replaceChildren();
  enumControls.clear();
  gradientControls.clear();
  colorListControls.clear();
  renderedFormAnimId = def ? def.id : null;
  if (!def || !def.params || !def.params.length) {
    setHidden(wrap, true);
    return;
  }
  setHidden(wrap, false);

  for (const p of def.params) {
    const inputId = paramInputId(p.key);
    const rawVal = values && values[p.key] !== undefined ? values[p.key] : p.default;

    if (p.type === "color_list") {
      const field = makeEl("fieldset", "param-row color-list");
      const rows = makeEl("div", "color-list-rows");
      const add = makeEl("button", "btn-secondary", "Add color");
      add.type = "button";
      add.dataset.liveControl = "1";
      const control = { inputs: [] };
      colorListControls.set(p.key, control);
      const draw = colors => {
        rows.replaceChildren();
        control.inputs = [];
        colors.forEach((color, index) => {
          const row = makeEl("div", "color-list-row");
          const input = makeEl("button", "color-trigger");
          input.type = "button";
          input.value = color;
          input.dataset.liveControl = "1";
          input.setAttribute("aria-label", `Change ${p.label} ${index + 1}`);
          const dot = makeEl("span", "swatch-chip");
          dot.style.setProperty("--swatch", color);
          const value = makeEl("span", "mono-input", color);
          input.append(dot, value);
          input.onclick = () => openColorDialog(input, dot, value, `${p.label} ${index + 1}`);
          control.inputs.push(input);
          row.append(input);
          for (const [label, target] of [["Up", index - 1], ["Down", index + 1], ["Remove", -1]]) {
            const button = makeEl("button", "btn-ghost", label);
            button.type = "button";
            button.dataset.liveControl = "1";
            button.disabled = target < 0 && label !== "Remove" || target >= colors.length || label === "Remove" && colors.length <= p.min;
            button.setAttribute("aria-label", `${label} ${p.label} ${index + 1}`);
            button.onclick = () => {
              const updated = control.inputs.map(item => item.value);
              if (label === "Remove") updated.splice(index, 1);
              else [updated[index], updated[target]] = [updated[target], updated[index]];
              draw(updated);
              control.inputs[Math.min(label === "Remove" ? index : target, control.inputs.length - 1)].focus();
              sendLiveNow({ strict: true });
            };
            row.append(button);
          }
          rows.append(row);
        });
        add.disabled = colors.length >= p.max;
      };
      add.onclick = () => {
        const colors = control.inputs.map(item => item.value);
        colors.push(colors.at(-1));
        draw(colors);
        control.inputs.at(-1).focus();
        sendLiveNow({ strict: true });
      };
      field.append(makeEl("legend", "", p.label), rows, add);
      draw(rawVal);
      container.append(field);
      continue;
    }

    if (p.type === "gradient") {
      if (!validGradient(rawVal)) continue;
      const row = makeEl("div", "param-row");
      const label = makeEl("label", "", p.label);
      label.htmlFor = inputId;
      const button = makeEl("button", "color-trigger");
      button.type = "button";
      button.id = inputId;
      button.dataset.liveControl = "1";
      const paletteName = makeEl("span", "gradient-name");
      paletteName.id = `${inputId}_name`;
      button.setAttribute("aria-describedby", paletteName.id);
      const preview = makeEl("span", "gradient-summary");
      button.append(paletteName, preview, makeEl("span", "color-trigger-action", "Edit"));
      const control = { stops: gradientStops(rawVal).map(stop => ({ ...stop })), paletteName, preview };
      gradientControls.set(p.key, control);
      paintGradientSummary(control);
      button.onclick = () => openGradientDialog(control);
      row.append(label, button);
      container.append(row);
      continue;
    }

    if (p.type === "enum") {
      const field = makeEl("fieldset", "param-row enum-field");
      const legend = makeEl("legend", "", p.label);
      const options = makeEl("div", "enum-options");
      const inputs = [];
      for (const option of p.options) {
        const label = makeEl("label", "enum-option");
        const input = makeEl("input");
        input.type = "radio";
        input.name = inputId;
        input.value = String(option.value);
        input.checked = option.value === rawVal;
        input.dataset.liveControl = "1";
        input.onchange = () => sendLiveNow({ strict: true });
        inputs.push(input);
        label.append(input, makeEl("span", "", option.label));
        options.append(label);
      }
      enumControls.set(p.key, inputs);
      field.append(legend, options);
      container.append(field);
      continue;
    }

    if (p.type === "integer") {
      container.append(
        buildRangeField({
          rangeId: `${inputId}_range`,
          numberId: inputId,
          label: p.label,
          min: p.min,
          max: p.max,
          value: rawVal
        })
      );
      continue;
    }

    const row = makeEl("div", "param-row");
    const label = makeEl("label", "", p.label);
    label.htmlFor = inputId;

    const input = makeEl("button", "color-trigger");
    input.type = "button";
    input.id = inputId;
    input.value = String(rawVal);
    input.dataset.liveControl = "1";
    const dot = makeEl("span", "swatch-chip");
    dot.style.setProperty("--swatch", String(rawVal));
    const value = makeEl("span", "mono-input", String(rawVal));
    input.append(dot, value, makeEl("span", "color-trigger-action", "Change"));
    input.onclick = () => openColorDialog(input, dot, value, p.label);
    row.append(label, input);
    container.append(row);
  }
}

function syncAnimationForm(animation) {
  if (!animationCatalog.length) return;
  const target = animation || config?.default_animation || defaultAnimationConfig(animationCatalog[0]);
  const def = findAnimationDef(target.id) || animationCatalog[0];
  if ($("animationId")) $("animationId").value = def.id;
  const speed = target.speed ?? 50;
  speedControl?.setValue(speed);
  renderParamFields(def, target.params || {});
  setLiveError("");
}

function currentLivePayload({ strict = false } = {}) {
  const bEl = $("brightness");
  if (!bEl || bEl.value === "") {
    if (strict) throw Error("Enter a Brightness value");
    return null;
  }
  const level = Number(bEl.value);
  if (!Number.isInteger(level)) {
    if (strict) throw Error("Enter a valid integer Brightness");
    return null;
  }
  if (level < 1 || level > 100) {
    if (strict) throw Error("Brightness must be between 1 and 100");
    return null;
  }
  if (!config) {
    if (strict) throw Error("No valid Brightness calibration loaded");
    return null;
  }
  const brightness = level;

  const animId = $("animationId")?.value || animationCatalog[0]?.id || "solid";
  const def = findAnimationDef(animId);
  if (!def) {
    if (strict) throw Error("Animation catalog not loaded");
    return null;
  }

  const rawSpeed = String($("animationSpeed")?.value ?? "").trim();
  const speed = Number(rawSpeed);
  if (!rawSpeed || !Number.isInteger(speed) || speed < 1 || speed > 100) {
    if (strict) throw Error("Speed must be an integer between 1 and 100");
    return null;
  }

  const params = {};
  for (const p of def.params || []) {
    if (p.type === "color_list") {
      const controls = colorListControls.get(p.key);
      const colors = controls?.inputs.map(input => input.value);
      if (!colors || colors.length < p.min || colors.length > p.max) {
        if (strict) throw Error(`${p.label} needs ${p.min} to ${p.max} colors`);
        return null;
      }
      try {
        params[p.key] = colors.map(normalizeHexColor);
      } catch (e) {
        if (strict) throw Error(`${p.label}: ${e.message}`);
        return null;
      }
      continue;
    }
    if (p.type === "gradient") {
      const controls = gradientControls.get(p.key);
      if (!controls || !validGradient({ stops: controls.stops })) {
        if (strict) throw Error(`${p.label} needs a valid gradient`);
        return null;
      }
      const palette = matchingGradientPalette(controls.stops);
      params[p.key] = palette ? { palette: palette.id } : { stops: controls.stops.map(stop => ({ ...stop })) };
      continue;
    }
    if (p.type === "enum") {
      const selected = enumControls.get(p.key)?.find(input => input.checked);
      const value = selected ? Number(selected.value) : NaN;
      if (!p.options.some(option => option.value === value)) {
        if (strict) throw Error(`Choose a valid ${p.label}`);
        return null;
      }
      params[p.key] = value;
      continue;
    }
    const input = $(paramInputId(p.key));
    if (!input) {
      if (strict) throw Error(`Missing input for ${p.label}`);
      return null;
    }
    const raw = String(input.value ?? "").trim();
    if (p.type === "color") {
      let normalized;
      try {
        normalized = normalizeHexColor(raw);
      } catch (e) {
        if (strict) throw Error(`${p.label}: ${e.message}`);
        return null;
      }
      params[p.key] = normalized;
    } else {
      const n = Number(raw);
      if (!raw || !Number.isInteger(n) || n < p.min || n > p.max) {
        if (strict) throw Error(`${p.label} must be an integer between ${p.min} and ${p.max}`);
        return null;
      }
      params[p.key] = n;
    }
  }

  return {
    action: "ad_hoc",
    brightness,
    animation: { id: def.id, speed, params }
  };
}

let liveFlushPromise = null;

async function flushLiveQueue() {
  if (liveFlushPromise) return liveFlushPromise;
  liveFlushPromise = (async () => {
    liveInFlight = true;
    let ok = true;
    try {
      while (liveQueuedPayload) {
        const payload = liveQueuedPayload;
        liveQueuedPayload = null;
        await api("/api/live", "POST", payload);
        lastSentLive = payload;
        setLiveError("");
        if (lastStatus) {
          lastStatus.active_preset = null;
          lastStatus.brightness = payload.brightness;
          lastStatus.animation = payload.animation;
          if (lastStatus.schedule) lastStatus.schedule.override = true;
          renderStatus(lastStatus);
          if (config) renderConfig(lastStatus);
        }
        liveDirtyUntil = Date.now() + 800;
      }
    } catch (error) {
      ok = false;
      setLiveError(error.message);
      notice(error.message, "error");
    } finally {
      liveInFlight = false;
      liveFlushPromise = null;
    }
    if (liveQueuedPayload) return flushLiveQueue();
    return ok;
  })();
  return liveFlushPromise;
}

function sendLiveNow({ strict = false } = {}) {
  if (liveDebounceTimer) {
    clearTimeout(liveDebounceTimer);
    liveDebounceTimer = null;
  }
  let payload;
  try {
    payload = currentLivePayload({ strict });
  } catch (error) {
    if (strict) {
      setLiveError(error.message);
      notice(error.message, "error");
    }
    return Promise.resolve(false);
  }
  if (!payload) return Promise.resolve(false);
  setLiveError("");
  liveQueuedPayload = payload;
  renderClockPreview();
  return flushLiveQueue();
}

function scheduleLiveSend(delayMs = 90) {
  renderClockPreview();
  if (liveDebounceTimer) clearTimeout(liveDebounceTimer);
  liveDebounceTimer = setTimeout(() => {
    liveDebounceTimer = null;
    sendLiveNow({ strict: false });
  }, delayMs);
}

function formatMinute(totalMinutes) {
  return `${String(Math.floor(totalMinutes / 60)).padStart(2, "0")}:${String(totalMinutes % 60).padStart(2, "0")}`;
}

function formatDuration(seconds) {
  if (seconds === null || seconds === undefined) return "unknown";
  if (seconds < 60) return `${seconds}s`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  const hours = Math.floor(seconds / 3600);
  const mins = Math.floor((seconds % 3600) / 60);
  return mins ? `${hours}h ${mins}m` : `${hours}h`;
}

function formatNextBoundary(utcSeconds) {
  if (utcSeconds === null || utcSeconds === undefined) return "None";
  const date = new Date(utcSeconds * 1000);
  if (Number.isNaN(date.getTime())) return "None";
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  const diffSec = Math.max(0, Math.round(utcSeconds - Date.now() / 1000));
  return `${hh}:${mm} local (in ${formatDuration(diffSec)})`;
}

function rssiQuality(rssi) {
  if (rssi === null || rssi === undefined) return "";
  if (rssi >= -60) return "strong";
  if (rssi >= -72) return "good";
  if (rssi >= -82) return "fair";
  return "weak";
}

function anyFault(status) {
  const f = status?.faults || {};
  return Boolean(f.wifi_disconnected || f.untrustworthy_time || f.stale_ntp);
}

function writesLocked(status) {
  const fw = status?.firmware || {};
  return Boolean(fw.pending_verify || fw.ota_state_known === false || status?.mapping_test?.paused);
}

function replaceOptions(select, options, initial) {
  if (!select) return;
  if (document.activeElement === select && select.options.length) return;
  const previous = select.options.length ? select.value : initial;
  select.replaceChildren();
  for (const [label, value] of options) select.add(new Option(label, value));
  if ([...select.options].some(option => option.value === previous)) select.value = previous;
}

function setActiveTab(name) {
  activeTab = name;
  setHidden(document.querySelector(".console-hero"), name === "mapping" || Boolean(lastStatus?.mapping_test?.paused));
  for (const tab of document.querySelectorAll(".tab")) {
    const selected = tab.dataset?.tab === name;
    tab.setAttribute("aria-selected", selected ? "true" : "false");
  }
  const panels = { control: "panelControl", schedule: "panelSchedule", mapping: "panelMapping", system: "panelSystem" };
  for (const [key, id] of Object.entries(panels)) {
    setHidden($(id), key !== name);
  }
  renderBanners(lastStatus);
  if (typeof updateMappingTest === "function") updateMappingTest();
  if (name === "mapping" && typeof animateMappingDot === "function" && mappingPreviewRaf === null) animateMappingDot();
}

function buildClockSvg() {
  const svg = $("clockSvg");
  if (!svg) return;
  const key = JSON.stringify(config?.strip ?? null);
  if (key === previewStripKey) return;
  previewStripKey = key;
  svg.replaceChildren();
  const pixels = displayPixels(config?.strip).filter(p => p.index !== null);
  previewColonSteps = Math.max(0, ...pixels.filter(p => p.group >= 28).map(p => p.dot + 1));
  for (const pixel of pixels) svg.appendChild(createDisplayPixel(pixel, "seg"));
}

function previewState() {
  if (!lastStatus) return null;
  const status = lastStatus;
  const configured = status.display?.configured !== false;
  const fault = anyFault(status);
  const local = status.local_time;
  let animation = status.animation || null;
  let brightness = status.brightness ?? config?.startup_brightness ?? 1;
  if (isLiveBusy() && local) {
    try {
      const draft = currentLivePayload({ strict: false });
      if (draft) {
        animation = draft.animation;
        brightness = draft.brightness;
      }
    } catch (_) {}
  }
  const effectiveAnimation = local ? (animation || config?.default_animation || startupAnimation()) : startupAnimation();
  return { configured, fault, local, brightness, animation: effectiveAnimation };
}

function paintClockPreview(phase) {
  const svg = $("clockSvg");
  const ps = previewState();
  if (!svg || !ps) return;

  const def = findAnimationDef(ps.animation?.id);
  if (!ps.animation || !def || def.params.some(param =>
    param.type === "gradient" && !validGradient(ps.animation.params?.[param.key]) ||
    param.type === "color_list" && (!Array.isArray(ps.animation.params?.[param.key]) ||
      ps.animation.params[param.key].length < param.min || ps.animation.params[param.key].length > param.max ||
      ps.animation.params[param.key].some(color => typeof color !== "string" || !/^#[0-9a-f]{6}$/i.test(color) || Math.max(...hexToRgb(color)) !== 255)))) {
    for (const seg of svg.querySelectorAll("[data-digit], [data-colon]")) {
      seg.setAttribute("class", "seg");
      seg.style.fill = "";
    }
    svg.setAttribute("aria-label", "Animation preview unavailable");
    return;
  }

  const { configured, fault, local, brightness, animation } = ps;
  const ratio = Math.max(0, Math.min(1, brightness / 100));
  const visualOpacity = configured ? (0.16 + 0.84 * Math.sqrt(ratio)).toFixed(2) : "0";
  const fallbackColor = firstColorParam(animation) || "#F0A448";
  const gamma = config?.strip?.color_gamma_tenths ?? 28;
  svg.style.setProperty("--seg-color", gammaCorrectColor(fallbackColor, gamma));
  svg.style.setProperty("--seg-opacity", visualOpacity);

  let digitMasks = [0x40, 0x40, 0x40, 0x40];
  let glyphs = ["hyphen", "hyphen", "hyphen", "hyphen"];
  let colonOn = fault;
  let ariaLabel = "Device Display mask showing four hyphens while awaiting trustworthy time";

  if (!configured) {
    digitMasks = [0, 0, 0, 0];
    glyphs = [null, null, null, null];
    colonOn = false;
    ariaLabel = "Device pixel output disabled";
  } else if (local && /^\d{2}:\d{2}$/.test(local)) {
    const [h24, m] = local.split(":").map(Number);
    const h12 = (h24 % 12) || 12;
    const d0 = Math.floor(h12 / 10);
    const d1 = h12 % 10;
    const d2 = Math.floor(m / 10);
    const d3 = m % 10;
    digitMasks = [
      d0 === 0 ? 0 : DIGIT_MASKS[d0],
      DIGIT_MASKS[d1],
      DIGIT_MASKS[d2],
      DIGIT_MASKS[d3]
    ];
    glyphs = [d0 === 0 ? null : d0, d1, d2, d3];
    colonOn = true;
    ariaLabel = `Device Display mask showing ${h12}:${String(m).padStart(2, "0")}${fault ? " with Fault color override on colon" : ""}`;
  }

  const factory = PREVIEW_RENDERERS[animation.id];
  const rawColorFor = factory ? factory(animation, phase, glyphs, colonOn, previewColonSteps) : () => fallbackColor;
  const colorFor = item => gammaCorrectColor(rawColorFor(item), gamma);

  for (const seg of svg.querySelectorAll("[data-digit]")) {
    const d = Number(seg.getAttribute("data-digit"));
    const s = Number(seg.getAttribute("data-seg"));
    const on = (digitMasks[d] & (1 << s)) !== 0;
    seg.setAttribute("class", on ? "seg seg-on" : "seg");
    if (on) {
      seg.style.fill = colorFor({
        digit: d,
        seg: s,
        position: Number(seg.getAttribute("data-position")),
        x: Number(seg.getAttribute("data-gx") || 0),
        y: Number(seg.getAttribute("data-gy") || 0)
      });
    } else {
      seg.style.fill = "";
    }
  }
  for (const col of svg.querySelectorAll("[data-colon]")) {
    const dotIdx = Number(col.getAttribute("data-colon") || 0);
    col.setAttribute("class", !colonOn ? "seg" : fault ? "seg seg-fault" : "seg seg-on");
    if (!colonOn || fault) {
      col.style.fill = "";
    } else {
      col.style.fill = colorFor({
        colonDot: dotIdx,
        x: Number(col.getAttribute("data-gx") || 0),
        y: Number(col.getAttribute("data-gy") || 0)
      });
    }
  }
  svg.setAttribute("aria-label", ariaLabel);
}

function stopPreviewLoop() {
  if (previewRaf !== null) {
    cancelAnimationFrame(previewRaf);
  }
  previewRaf = null;
  previewLastTs = null;
}

function stepPreview(ts) {
  previewRaf = null;
  const ps = previewState();
  if (!ps || !ps.animation || !ps.configured || document.hidden) {
    previewLastTs = null;
    return;
  }
  if (previewAnimId !== ps.animation.id) {
    previewAnimId = ps.animation.id;
    previewPhase = 0;
    previewLastTs = ts;
  } else if (previewLastTs !== null) {
    const dt = Math.min(250, Math.max(0, ts - previewLastTs));
    previewPhase += dt * (ps.animation.speed ?? 50);
    previewLastTs = ts;
  } else {
    previewLastTs = ts;
  }
  paintClockPreview(previewPhase);
  previewRaf = requestAnimationFrame(stepPreview);
}

function renderClockPreview() {
  buildClockSvg();
  const ps = previewState();
  if (!ps) return;
  if (ps.animation && previewAnimId !== ps.animation.id) {
    previewAnimId = ps.animation.id;
    previewPhase = 0;
    previewLastTs = null;
  }
  paintClockPreview(previewPhase);
  if (ps.animation && ps.configured && !document.hidden) {
    if (previewRaf === null) previewRaf = requestAnimationFrame(stepPreview);
  } else {
    stopPreviewLoop();
  }
}

function makePill(text, tone = "neutral") {
  return makeEl("span", `pill pill-${tone}`, text);
}

function addMetric(parent, label, valueText, { swatch = null, multi = false, sub = null } = {}) {
  const wrap = makeEl("div", "metric");
  const dt = makeEl("dt", "", label);
  const dd = makeEl("dd");
  if (swatch || multi) {
    const chip = makeEl("span", multi ? "dot swatch-multi" : "dot");
    if (swatch) chip.style.setProperty("--swatch", swatch);
    dd.append(chip);
  }
  dd.append(makeEl("span", "", valueText));
  if (sub) dd.append(makeEl("span", "metric-sub", sub));
  wrap.append(dt, dd);
  parent.append(wrap);
}

function addDetail(parent, label, valueText) {
  const wrap = makeEl("div");
  wrap.append(makeEl("dt", "", label), makeEl("dd", "", valueText));
  parent.append(wrap);
}

function renderBanners(status) {
  const box = $("banners");
  if (!box) return;
  box.replaceChildren();

  const addBanner = (tag, text, danger = false) => {
    const el = makeEl("div", danger ? "banner banner-danger" : "banner");
    el.setAttribute("role", danger ? "alert" : "status");
    el.append(makeEl("span", "banner-tag", tag), makeEl("span", "", text));
    box.append(el);
    return el;
  };

  if (offlineError) {
    addBanner(
      rebootWatch ? "Rebooting" : "Offline",
      rebootWatch
        ? "Waiting for the Device to restart and reconnect…"
        : `Lost connection to Device (${offlineError}). Retrying automatically every 5 seconds.`,
      !rebootWatch
    );
  }

  if (!status) return;

  if (status.mapping_test?.paused && activeTab !== "mapping") {
    const banner = addBanner("Mapping mode", "Clock paused.");
    banner.classList.add("mapping-mode-banner");
    const exit = makeEl("button", "btn-secondary btn-sm mapping-banner-exit", "Exit mapping mode");
    exit.type = "button";
    exit.disabled = typeof exitMappingMode !== "function" || mappingBusy || Boolean(offlineError);
    exit.onclick = () => mappingAction(exitMappingMode);
    banner.append(exit);
  }
  if (status.display?.configured === false) {
    addBanner(
      "Output off",
      "New Pixel output disabled: configuration missing, invalid, or uncalibrated. An earlier frame may remain latched without a power cutoff.",
      true
    );
  }
  if (status.display?.error) addBanner("Config error", status.display.error, true);
  if (status.display?.driver_error) addBanner("Driver fault", status.display.driver_error, true);

  const faultLabels = {
    wifi_disconnected: "WiFi disconnected for at least 60 seconds (Fault color override on colon).",
    untrustworthy_time: "Time has been untrustworthy for at least 60 seconds (Fault color override on colon).",
    stale_ntp: "NTP correction is more than three hours old (Fault color override on colon)."
  };
  for (const [key, msg] of Object.entries(faultLabels)) {
    if (status.faults?.[key]) addBanner("Fault", msg, false);
  }

  if (status.firmware?.pending_verify) {
    addBanner(
      "Pending verify",
      "New firmware image is awaiting boot health confirmation. Configuration, Preset, and OTA writes are temporarily locked.",
      false
    );
  } else if (status.firmware?.ota_state_known === false) {
    addBanner(
      "OTA state unknown",
      "Firmware OTA verification state is unknown. Configuration, Preset, and OTA writes are disabled.",
      false
    );
  }
}

function renderStatus(status) {
  setHidden(document.querySelector(".console-hero"), activeTab === "mapping" || Boolean(status.mapping_test?.paused));
  const out = $("status");
  if (out) {
    out.replaceChildren();
    const active = status.brightness === null ? "Startup" : status.active_preset || "Ad-hoc";
    const brightnessValue = status.brightness === null ? "Startup" : brightnessText(status.brightness);
    addMetric(out, "Active Preset", active, {
      sub: status.schedule?.override ? "Override active" : status.schedule?.rule_count ? "From Schedule" : null
    });
    addMetric(out, "Brightness", brightnessValue);
    const swatch = animationSwatch(status.animation);
    addMetric(out, "Animation", animationText(status.animation), {
      swatch,
      multi: Boolean(status.animation && !swatch)
    });
    addMetric(out, "Next Schedule change", formatNextBoundary(status.schedule?.next_boundary_utc), {
      sub: `${status.schedule?.rule_count ?? 0} rule${status.schedule?.rule_count === 1 ? "" : "s"}`
    });
  }

  const details = $("systemDetails");
  if (details) {
    details.replaceChildren();
    addDetail(details, "Hostname", status.hostname || "esp-clock");
    addDetail(details, "mDNS", status.wifi?.mdns_hostname || "none");
    addDetail(
      details,
      "WiFi",
      status.wifi?.connected
        ? `${status.wifi.ip || "connected"} (${status.wifi.rssi} dBm, ${rssiQuality(status.wifi.rssi)})`
        : `Disconnected (${formatDuration(status.wifi?.disconnected_seconds)})`
    );
    addDetail(details, "Local time", `${status.local_time || "unavailable"} (${status.time_source})`);
    addDetail(
      details,
      "NTP sync",
      `${status.ntp_succeeded ? "Succeeded" : "Not yet synced"} · age ${formatDuration(status.last_ntp_age_seconds)}`
    );
    const fw = status.firmware || {};
    addDetail(details, "Firmware", `v${fw.version || "unknown"} · partition ${fw.partition || "unknown"}`);
    addDetail(
      details,
      "Boot confirmation",
      fw.pending_verify ? "Pending verification" : fw.confirmed ? "Confirmed" : "Unconfirmed"
    );
    if (config) {
      addDetail(
        details,
        "Pixel strip",
        `${config.strip?.pixel_count ?? "?"} Pixels · GPIO ${config.strip?.data_pin ?? "?"} · ${config.strip?.color_order ?? "?"}`
      );
      addDetail(
        details,
        "Calibration",
        config.calibration_confirmed
          ? `Confirmed · raw ceiling ${config.calibrated_ceiling} (raw minimum ${config.minimum_brightness})`
          : `Uncalibrated (raw ceiling ${config.calibrated_ceiling})`
      );
    }
  }

  const bootPill = $("telemetryBoot");
  if (bootPill) {
    const health = status.firmware?.boot_health || "unknown";
    bootPill.textContent = `Boot: ${health}`;
    bootPill.className = health === "passed" ? "pill pill-ok" : "pill pill-warn";
  }

  if ($("otaVersion")) {
    $("otaVersion").textContent = status.firmware?.version
      ? `Running v${status.firmware.version} (${status.firmware.partition || "?"})`
      : "";
  }
  if ($("scheduleNext")) {
    $("scheduleNext").textContent = `Next change: ${formatNextBoundary(status.schedule?.next_boundary_utc)}`;
  }

  const calBadge = $("calBadge");
  if (calBadge) {
    if (!config) {
      calBadge.textContent = "No valid config";
      calBadge.className = "pill pill-danger";
    } else if (config.calibration_confirmed) {
      calBadge.textContent = `Calibrated · raw ceiling ${config.calibrated_ceiling}`;
      calBadge.className = "pill pill-ok";
    } else {
      calBadge.textContent = "Uncalibrated";
      calBadge.className = "pill pill-warn";
    }
  }

  const resumeBtn = $("resume");
  if (resumeBtn) {
    resumeBtn.disabled = !status.schedule?.override;
  }

  const locked = writesLocked(status);
  for (const id of ["updatePreset", "openSavePreset", "savePreset", "putRule", "setDefault", "import"]) {
    if ($(id)) $(id).disabled = locked || (id === "openSavePreset" && !config) ||
      (savingPreset && ["updatePreset", "openSavePreset", "savePreset"].includes(id));
  }
  if ($("updatePreset")) {
    $("updatePreset").textContent = editingPreset ? `Save ${editingPreset}` : "Save";
    $("updatePreset").hidden = !editingPreset;
  }
  if ($("openSavePreset")) $("openSavePreset").className = editingPreset ? "btn-secondary" : "btn-primary";

  renderBanners(status);
  renderClockPreview();
}

function presetReferences(name) {
  const refs = [];
  if (!config) return refs;
  const lower = name.toLowerCase();
  if (config.default_preset && config.default_preset.toLowerCase() === lower) refs.push("default Preset");
  if (config.schedule?.some(r => r.preset.toLowerCase() === lower)) refs.push("Schedule");
  return refs;
}

function confirmModal({ title, message, extra = "", okLabel = "Confirm", danger = true }) {
  const dialog = $("confirmDialog");
  $("confirmTitle").textContent = title;
  $("confirmMessage").textContent = message;
  const extraEl = $("confirmExtra");
  extraEl.textContent = extra;
  extraEl.hidden = !extra;
  const okBtn = $("confirmOk");
  okBtn.textContent = okLabel;
  okBtn.className = danger ? "btn-danger" : "btn-primary";

  return new Promise(resolve => {
    const finish = confirmed => {
      dialog.onclose = null;
      $("confirmCancel").onclick = null;
      resolve(confirmed);
    };
    $("confirmCancel").onclick = () => {
      dialog.close("cancel");
    };
    dialog.onclose = () => finish(dialog.returnValue === "confirm");
    okBtn.value = "confirm";
    dialog.returnValue = "";
    dialog.showModal();
  });
}

function startScheduleEdit(rule) {
  editingRuleMinute = rule.start_minute;
  if ($("ruleTime")) $("ruleTime").value = formatMinute(rule.start_minute);
  if ($("rulePreset")) $("rulePreset").value = rule.preset;
  if ($("putRule")) $("putRule").textContent = "Save rule";
  setHidden($("cancelRuleEdit"), false);
  $("ruleTime").focus();
}

function cancelScheduleEdit() {
  editingRuleMinute = null;
  if ($("ruleTime")) $("ruleTime").value = "";
  if ($("putRule")) $("putRule").textContent = "Add rule";
  setHidden($("cancelRuleEdit"), true);
}

function openRenameDialog(oldName) {
  const dialog = $("renameDialog");
  $("oldName").value = oldName;
  $("newName").value = oldName;
  if ($("renameSubtitle")) $("renameSubtitle").textContent = `Renaming "${oldName}" updates all Schedule and default references.`;
  dialog.showModal();
  $("newName").focus();
  $("newName").select();
}

function presetMatchesName(name) {
  const lower = String(name || "").trim().toLowerCase();
  if (!lower || !config?.presets) return false;
  return config.presets.some(p => p.name.toLowerCase() === lower);
}

function updateSavePresetButtonLabel() {
  const btn = $("savePreset");
  if (!btn) return;
  btn.textContent = presetMatchesName($("saveName")?.value) ? "Overwrite" : "Save";
}

function openInlineSavePreset() {
  if (!config) {
    notice("No valid configuration loaded", "error");
    return;
  }
  try {
    currentLivePayload({ strict: true });
    setLiveError("");
  } catch (error) {
    setLiveError(error.message);
    notice(error.message, "error");
    return;
  }
  if ($("saveName")) $("saveName").value = "";
  updateSavePresetButtonLabel();
  setHidden($("saveInlineForm"), false);
  setHidden($("presetActions"), true);
  $("saveName").focus();
}

function closeInlineSavePreset() {
  setHidden($("saveInlineForm"), true);
  setHidden($("presetActions"), false);
}

async function saveCurrentToPreset(name, trigger = null, update = false) {
  const trimmed = String(name || "").trim();
  if (!trimmed) {
    notice("Enter a Preset name", "error");
    return false;
  }
  if (savingPreset) return false;
  savingPreset = true;
  if (trigger) trigger.disabled = true;
  try {
    if (update) {
      const latest = await api("/api/config");
      if (!latest.presets?.some(p => p.name.toLowerCase() === trimmed.toLowerCase())) {
        notice(`Preset "${trimmed}" no longer exists`, "error");
        return false;
      }
      if (editingPreset !== trimmed) {
        notice("The Preset being edited changed. Check the current selection before saving.", "error");
        return false;
      }
    }
    const overwrite = update || presetMatchesName(trimmed);
    const ok = await sendLiveNow({ strict: true });
    if (!ok) return false;
    if (update && editingPreset !== trimmed) {
      notice("The Preset being edited changed. Check the current selection before saving.", "error");
      return false;
    }
    const saved = await action(
      () => api("/api/live", "POST", { action: "save_to_preset", name: trimmed, overwrite }),
      { trigger, successText: overwrite ? `Overwrote "${trimmed}"` : `Saved Preset "${trimmed}"` }
    );
    if (saved) {
      editingPreset = config?.presets.find(p => p.name.toLowerCase() === trimmed.toLowerCase())?.name || trimmed;
      lastSentLive = null;
      closeInlineSavePreset();
    }
    return saved;
  } catch (error) {
    notice(error.message, "error");
    return false;
  } finally {
    savingPreset = false;
    if (lastStatus) renderStatus(lastStatus);
    else if (trigger) trigger.disabled = false;
  }
}

function makeSwatchChip(animation) {
  const col = animationSwatch(animation);
  const chip = makeEl("span", col ? "swatch-chip" : "swatch-chip swatch-multi");
  if (col) chip.style.setProperty("--swatch", col);
  return chip;
}

function renderConfig(status) {
  const list = $("presets");
  const schedule = $("schedule");
  if (list) list.replaceChildren();
  if (schedule) schedule.replaceChildren();

  if (!config) {
    for (const id of ["rulePreset", "defaultPreset"]) {
      if ($(id)) $(id).replaceChildren();
    }
    if ($("presetCount")) $("presetCount").textContent = "0 saved";
    if ($("tabScheduleCount")) $("tabScheduleCount").textContent = "0";
    if (list) list.append(makeEl("div", "empty-state", "No valid configuration loaded. Import a calibrated configuration in the System tab first."));
    if (schedule) schedule.append(makeEl("div", "empty-state", "No valid configuration loaded."));
    return;
  }

  const locked = writesLocked(status);
  const presetOptions = config.presets.map(p => [p.name, p.name]);
  replaceOptions($("rulePreset"), presetOptions, "");
  replaceOptions($("defaultPreset"), [["None", ""], ...presetOptions], config.default_preset || "");

  if ($("presetCount")) $("presetCount").textContent = `${config.presets.length} saved`;
  if ($("tabScheduleCount")) $("tabScheduleCount").textContent = String(config.schedule.length);

  if (list) {
    if (!config.presets.length) {
      list.append(makeEl("div", "empty-state", "No Presets yet. Adjust Live control and click Save new Preset."));
    } else {
      for (const preset of config.presets) {
        const isActive = status.active_preset && status.active_preset.toLowerCase() === preset.name.toLowerCase();
        const isDefault = config.default_preset && config.default_preset.toLowerCase() === preset.name.toLowerCase();
        const refs = presetReferences(preset.name);

        const row = makeEl("div", isActive ? "item-row item-row-active" : "item-row");
        const main = makeEl("div", "item-main");
        const chip = makeSwatchChip(preset.animation);

        const info = makeEl("div", "item-info");
        const title = makeEl("div", "item-title");
        title.append(makeEl("span", "", preset.name));
        if (isActive) title.append(makePill("Active", "ok"));
        if (isDefault) title.append(makePill("Default", "neutral"));

        const meta = makeEl("div", "item-meta", `${animationText(preset.animation)} · Brightness ${brightnessText(preset.brightness)}`);
        info.append(title, meta);
        main.append(chip, info);

        const actions = makeEl("div", "item-actions");
        const useBtn = makeEl("button", isActive ? "btn-ghost btn-sm" : "btn-secondary btn-sm", isActive ? "Active" : "Activate");
        useBtn.type = "button";
        useBtn.disabled = Boolean(isActive);
        useBtn.onclick = () => action(
          async () => {
            await api("/api/live", "POST", { action: "select_preset", preset: preset.name });
            editingPreset = null;
            lastSentLive = null;
          },
          { trigger: useBtn, successText: `Activated "${preset.name}"` }
        );

        const renameBtn = makeEl("button", "btn-ghost btn-sm", "Rename");
        renameBtn.type = "button";
        renameBtn.disabled = locked;
        renameBtn.onclick = () => openRenameDialog(preset.name);

        const delBtn = makeEl("button", "btn-danger btn-sm", "Delete");
        delBtn.type = "button";
        delBtn.disabled = locked || refs.length > 0;
        if (refs.length > 0) {
          delBtn.setAttribute("title", `In use by: ${refs.join(", ")}`);
        }
        delBtn.onclick = async () => {
          const ok = await confirmModal({
            title: `Delete Preset "${preset.name}"?`,
            message: "This removes the saved Preset from Device storage. If active, its current settings remain live as ad-hoc.",
            okLabel: "Delete Preset",
            danger: true
          });
          if (!ok) return;
          await action(
            () => api("/api/presets", "POST", { action: "delete", name: preset.name }),
            { trigger: delBtn, successText: `Deleted "${preset.name}"` }
          );
        };

        actions.append(useBtn, renameBtn, delBtn);
        row.append(main, actions);
        list.append(row);
      }
    }
  }

  if (schedule) {
    const sorted = [...config.schedule].sort((a, b) => a.start_minute - b.start_minute);
    if (!sorted.length) {
      schedule.append(makeEl("div", "empty-state", "No Schedule rules defined. The Device uses the default Preset or manual Live control."));
    } else {
      for (const rule of sorted) {
        const time = formatMinute(rule.start_minute);
        const matched = config.presets.find(p => p.name.toLowerCase() === rule.preset.toLowerCase());
        const row = makeEl("div", "item-row");
        const main = makeEl("div", "item-main");
        main.append(makeEl("span", "time-badge", time));
        if (matched?.animation) {
          main.append(makeSwatchChip(matched.animation));
        }
        const info = makeEl("div", "item-info");
        info.append(makeEl("div", "item-title", rule.preset));
        if (matched) {
          info.append(makeEl("div", "item-meta", `Brightness ${brightnessText(matched.brightness)} · ${animationText(matched.animation)}`));
        }
        main.append(info);

        const actions = makeEl("div", "item-actions");
        const editBtn = makeEl("button", "btn-ghost btn-sm", "Edit");
        editBtn.type = "button";
        editBtn.disabled = locked;
        editBtn.onclick = () => startScheduleEdit(rule);
        const delBtn = makeEl("button", "btn-danger btn-sm", "Delete");
        delBtn.type = "button";
        delBtn.disabled = locked;
        delBtn.onclick = async () => {
          const ok = await confirmModal({
            title: `Delete ${time} Schedule rule?`,
            message: `Deletes "${time} → ${rule.preset}" and resets any active live override.`,
            okLabel: "Delete rule",
            danger: true
          });
          if (!ok) return;
          const deleted = await action(() => {
            const current = candidate();
            current.schedule = current.schedule.filter(r => r.start_minute !== rule.start_minute);
            return api("/api/config", "PUT", current);
          }, { trigger: delBtn, successText: `Deleted ${time} rule` });
          if (deleted && editingRuleMinute === rule.start_minute) cancelScheduleEdit();
        };

        actions.append(editBtn, delBtn);
        row.append(main, actions);
        schedule.append(row);
      }
    }
  }
}

async function ensureCatalog() {
  if (animationCatalog.length) return;
  const [loaded, palettes] = await Promise.all([api("/api/animations"), api("/api/palettes")]);
  const keyPattern = /^[a-z][a-z0-9_]*$/;
  const validPalettes = Array.isArray(palettes) && palettes.length &&
    palettes.every(palette => palette && typeof palette.id === "string" && keyPattern.test(palette.id) &&
      typeof palette.name === "string" && palette.name.trim() &&
      palette.gradient?.stops && validGradient(palette.gradient)) &&
    new Set(palettes.map(palette => palette.id)).size === palettes.length;
  const validAnimations = validPalettes && Array.isArray(loaded) && loaded.length &&
    loaded.every(animation => animation && typeof animation.id === "string" && keyPattern.test(animation.id) &&
      typeof animation.name === "string" && animation.name.trim() &&
      Array.isArray(animation.params) && animation.params.length <= 8 &&
      animation.params.every(param => {
        if (!param || typeof param.key !== "string" || !keyPattern.test(param.key) ||
            typeof param.label !== "string" || !param.label.trim()) return false;
        switch (param.type) {
          case "color":
            return validAnimationColor(param.default);
          case "gradient":
            return validGradient(param.default, palettes);
          case "color_list":
            return Number.isInteger(param.min) && Number.isInteger(param.max) &&
              param.min >= 1 && param.min <= param.max && param.max <= 7 &&
              Array.isArray(param.default) && param.default.length >= param.min &&
              param.default.length <= param.max && param.default.every(validAnimationColor);
          case "integer":
            return Number.isInteger(param.min) && Number.isInteger(param.max) &&
              param.min >= -2147483648 && param.min <= param.max && param.max <= 2147483647 &&
              Number.isInteger(param.default) && param.default >= param.min && param.default <= param.max;
          case "enum":
            return Array.isArray(param.options) && param.options.length > 0 &&
              param.options.every(option => option && Number.isInteger(option.value) &&
                option.value >= -2147483648 && option.value <= 2147483647 &&
                typeof option.label === "string" && option.label.trim()) &&
              new Set(param.options.map(option => option.value)).size === param.options.length &&
              param.options.some(option => option.value === param.default);
          default:
            return false;
        }
      }) && new Set(animation.params.map(param => param.key)).size === animation.params.length) &&
    new Set(loaded.map(animation => animation.id)).size === loaded.length;
  if (!validAnimations) {
    throw Error("Invalid animation or palette catalog");
  }
  gradientPalettes = palettes;
  animationCatalog = loaded;
  renderAnimationOptions();
}

function isEditingLiveInput() {
  if ($("colorDialog")?.open) return true;
  if ($("gradientDialog")?.open) return true;
  const el = document.activeElement;
  if (!el) return false;
  return el.id === "animationId" || Boolean(el.dataset?.liveControl);
}

async function refresh(forceConfig = false) {
  if (refreshing) {
    if (!forceConfig) return refreshing;
    await refreshing;
  }
  const run = (async () => {
    await ensureCatalog();
    const status = await api("/api/status");
    const wasRebooting = rebootWatch;
    offlineError = null;
    rebootWatch = false;
    lastStatus = status;

    const epoch = status.config_epoch ?? null;
    if (forceConfig || config === null || epoch === null || epoch !== lastConfigEpoch) {
      try {
        config = await api("/api/config");
        lastConfigEpoch = epoch;
      } catch (_) {
        config = null;
        lastConfigEpoch = null;
      }
      renderConfig(status);
    } else if (config) {
      renderConfig(status);
    }

    if (editingPreset && (!presetMatchesName(editingPreset) ||
        (status.active_preset && status.active_preset.toLowerCase() !== editingPreset.toLowerCase()))) {
      editingPreset = null;
    }
    if (!isLiveBusy() && !isEditingLiveInput()) {
      const sameLive = lastSentLive && status.brightness === lastSentLive.brightness &&
        status.animation?.id === lastSentLive.animation.id && status.animation?.speed === lastSentLive.animation.speed &&
        JSON.stringify(Object.entries(status.animation.params || {}).sort()) ===
          JSON.stringify(Object.entries(lastSentLive.animation.params || {}).sort());
      editingPreset = status.active_preset || (sameLive ? editingPreset : null);
      if (!presetMatchesName(editingPreset)) editingPreset = null;
      if (!sameLive) lastSentLive = null;
      renderAnimationOptions();
      if (animationCatalog.length) {
        const targetAnim = status.animation || config?.default_animation || defaultAnimationConfig(animationCatalog[0]);
        syncAnimationForm(targetAnim);
      }
      if (config) {
        const brightness = status.brightness ?? config.default_brightness ?? 1;
        brightnessControl?.setValue(brightness);
      }
    } else if (!renderedFormAnimId && animationCatalog.length) {
      renderAnimationOptions();
      syncAnimationForm(status.animation || config?.default_animation || defaultAnimationConfig(animationCatalog[0]));
    }

    renderStatus(status);
    if (typeof syncMapping === "function") syncMapping();
    if (wasRebooting) notice("Device is back online", "ok");
  })();
  refreshing = run;
  try {
    await run;
  } catch (error) {
    offlineError = error.message || "unreachable";
    renderBanners(lastStatus);
    throw error;
  } finally {
    if (refreshing === run) refreshing = null;
  }
}

function candidate() {
  if (!config) throw Error("No valid configuration");
  return JSON.parse(JSON.stringify(config));
}

function submitRename() {
  return action(async () => {
    await api("/api/presets", "POST", {
      action: "rename",
      old: $("oldName").value,
      new: $("newName").value
    });
    $("renameDialog").close();
  }, { trigger: $("rename"), successText: "Preset renamed" });
}

async function putScheduleRule() {
  const saved = await action(() => {
    const current = candidate();
    const parts = $("ruleTime").value.split(":").map(Number);
    if (parts.length !== 2 || parts.some(Number.isNaN)) throw Error("Choose a start time");
    const minute = parts[0] * 60 + parts[1];
    current.schedule = current.schedule.filter(
      rule => rule.start_minute !== minute && rule.start_minute !== editingRuleMinute
    );
    current.schedule.push({ start_minute: minute, preset: $("rulePreset").value });
    current.schedule.sort((a, b) => a.start_minute - b.start_minute);
    return api("/api/config", "PUT", current);
  }, { trigger: $("putRule"), successText: "Schedule updated" });
  if (saved) cancelScheduleEdit();
  return saved;
}

function saveDefaultPreset() {
  return action(() => {
    const current = candidate();
    current.default_preset = $("defaultPreset").value || null;
    return api("/api/config", "PUT", current);
  }, { trigger: $("setDefault"), successText: "Default Preset saved" });
}

async function loadEditor(path, label) {
  setHidden($("configError"), true);
  try {
    $("config").value = JSON.stringify(await api(path), null, 2);
    notice(`${label} loaded into editor (not yet imported)`, "warn");
  } catch (error) {
    notice(error.message, "error");
  }
}

async function importConfig() {
  const errEl = $("configError");
  setHidden(errEl, true);
  let parsed;
  try {
    parsed = JSON.parse($("config").value);
  } catch (error) {
    if (errEl) {
      errEl.textContent = `Invalid JSON: ${error.message}`;
      errEl.hidden = false;
    }
    notice("Configuration JSON could not be parsed", "error");
    return;
  }

  const calText = parsed.calibration_confirmed
    ? `Confirmed (raw ceiling ${parsed.calibrated_ceiling}, raw minimum ${parsed.minimum_brightness})`
    : "NOT CONFIRMED — Device will keep Pixel output disabled";
  const summary = [
    `Hostname:     ${parsed.hostname ?? "(missing)"}`,
    `Pixels:       ${parsed.strip?.pixel_count ?? "?"} on GPIO ${parsed.strip?.data_pin ?? "?"}`,
    `Calibration:  ${calText}`,
    `Presets:      ${Array.isArray(parsed.presets) ? parsed.presets.length : 0}`,
    `Schedule:     ${Array.isArray(parsed.schedule) ? parsed.schedule.length : 0} rules`
  ].join("\n");

  const ok = await confirmModal({
    title: "Validate and import configuration?",
    message: "Importing replaces the saved Device configuration and resets any active live override.",
    extra: summary,
    okLabel: "Import configuration",
    danger: true
  });
  if (!ok) return;

  const success = await action(
    () => api("/api/config", "PUT", parsed),
    { trigger: $("import"), successText: "Configuration validated and imported" }
  );
  if (!success && errEl && $("notice")) {
    errEl.textContent = $("notice").textContent;
    errEl.hidden = false;
  }
}

function checkFirmwareFile() {
  const file = $("firmware")?.files?.[0];
  const warn = $("firmwareWarn");
  if (!warn) return true;
  if (!file) {
    warn.hidden = true;
    return true;
  }
  const name = String(file.name || "").toLowerCase();
  if (name.includes("fullrecovery") || name.includes("recovery") || name.includes("bootloader")) {
    warn.textContent = `Blocked: "${file.name}" looks like a recovery or bootloader image. Select the app-only app.bin.`;
    warn.hidden = false;
    return false;
  }
  if (name && !name.endsWith(".bin")) {
    warn.textContent = `Warning: "${file.name}" does not end in .bin. Verify this is an app-only ESP32 firmware image.`;
    warn.hidden = false;
    return true;
  }
  warn.hidden = true;
  return true;
}

function startFirmwareUpload(file) {
  if (typeof prepareMappingOta === "function") prepareMappingOta();
  $("upload").disabled = true;
  $("progress").value = 0;
  $("uploadStatus").textContent = "Uploading firmware…";
  const request = new XMLHttpRequest();
  request.open("POST", "/api/ota");
  request.setRequestHeader("Content-Type", "application/octet-stream");
  request.upload.onprogress = event => {
    if (event.lengthComputable) $("progress").value = 100 * event.loaded / event.total;
  };
  request.onload = () => {
    if (request.status === 200) {
      rebootWatch = true;
      $("progress").value = 100;
      $("uploadStatus").textContent = "Update accepted; Device is rebooting and will reconnect shortly.";
      notice("Firmware accepted; rebooting Device", "ok");
    } else {
      let error = request.responseText;
      try { error = JSON.parse(error).error || error; } catch (_) {}
      $("uploadStatus").textContent = `Update failed: ${error}`;
      notice(`Update failed: ${error}`, "error");
    }
  };
  request.onerror = () => {
    $("uploadStatus").textContent = "Upload failed";
    notice("Upload failed", "error");
  };
  request.onloadend = () => { $("upload").disabled = false; };
  try { request.send(file); } catch (error) {
    $("upload").disabled = false;
    $("uploadStatus").textContent = `Upload failed: ${error.message}`;
    notice(`Upload failed: ${error.message}`, "error");
  }
}

function uploadFirmware() {
  const file = $("firmware").files[0];
  if (!file) { notice("Choose app.bin first", "error"); return; }
  if (!checkFirmwareFile()) {
    notice("Refusing to upload a recovery/bootloader image over OTA", "error");
    return;
  }
  const sizeKb = file.size ? `${Math.round(file.size / 1024)} KiB` : "unknown size";
  return confirmModal({
    title: "Upload firmware image?",
    message: "The Device will verify the image, flash the inactive partition, and reboot automatically if accepted. The reboot exits mapping mode.",
    extra: `File: ${file.name || "app.bin"}\nSize: ${sizeKb}`,
    okLabel: "Upload & reboot",
    danger: true
  }).then(ok => {
    if (ok) startFirmwareUpload(file);
  });
}

async function rebootDevice() {
  const ok = await confirmModal({
    title: "Reboot Device now?",
    message: "The Device will restart immediately and drop this connection for several seconds.",
    okLabel: "Reboot Device",
    danger: true
  });
  if (!ok) return;
  try {
    await api("/api/reboot", "POST", {});
    rebootWatch = true;
    notice("Device is rebooting; waiting for reconnect…", "warn");
  } catch (error) {
    notice(error.message, "error");
  }
}

// Wire events
buildClockSvg();

for (const tab of document.querySelectorAll(".tab")) {
  tab.onclick = () => setActiveTab(tab.dataset.tab);
}
if ($("toastClose")) $("toastClose").onclick = () => setHidden($("toast"), true);
if ($("renameCancel")) $("renameCancel").onclick = () => $("renameDialog").close();
if ($("savePresetCancel")) $("savePresetCancel").onclick = () => closeInlineSavePreset();

for (const id of ["colorHue", "colorSaturation"]) {
  if ($(id)) $(id).oninput = () => {
    const color = colorFromHueSaturation(Number($("colorHue").value), Number($("colorSaturation").value));
    setColorPicker(color, false);
    colorPickerOnChange?.(color);
  };
}
if ($("colorHex")) $("colorHex").onchange = () => {
  if (readColorHex()) colorPickerOnChange?.($("colorHex").value);
};
if ($("colorCancel")) $("colorCancel").onclick = () => $("colorDialog").close();
if ($("colorForm")) $("colorForm").onsubmit = e => {
  e.preventDefault();
  if (!colorTarget || !readColorHex()) return;
  const hex = $("colorHex").value;
  colorTarget.input.value = hex;
  colorTarget.dot.style.setProperty("--swatch", hex);
  colorTarget.value.textContent = hex;
  $("colorDialog").close();
  return sendLiveNow({ strict: true });
};

if ($("gradientPalette")) $("gradientPalette").onkeydown = event => {
  if (!["ArrowDown", "ArrowUp"].includes(event.key)) return;
  event.preventDefault();
  $("gradientPalettes").showPopover();
};
if ($("gradientPalettes")) {
  const palettes = $("gradientPalettes");
  palettes.onbeforetoggle = event => {
    if (event.newState !== "open") return;
    const box = $("gradientPalette").getBoundingClientRect();
    const viewport = document.documentElement;
    const width = Math.min(Math.max(box.width, 300), viewport.clientWidth - 28);
    Object.assign(palettes.style, {
      width: `${width}px`,
      left: `${Math.max(14, box.right - width)}px`,
      top: `${box.bottom + 6}px`,
      maxHeight: `${Math.max(0, Math.min(288, viewport.clientHeight - box.bottom - 20))}px`
    });
  };
  palettes.ontoggle = event => {
    const open = event.newState === "open";
    $("gradientPalette").setAttribute("aria-expanded", String(open));
    if (open) {
      const selected = [...palettes.children].find(button => button.getAttribute("aria-selected") === "true") || palettes.children[0];
      selected?.focus({ preventScroll: true });
      selected?.scrollIntoView({ block: "nearest" });
    }
  };
  palettes.onkeydown = event => {
    if (event.key === "Tab") {
      palettes.hidePopover();
      $("gradientPalette").focus({ preventScroll: true });
      return;
    }
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const buttons = [...palettes.children], current = buttons.indexOf(event.target);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (current + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next]?.focus();
  };
  globalThis.addEventListener("resize", () => {
    if (!palettes.matches(":popover-open")) return;
    palettes.hidePopover();
    $("gradientPalette").focus({ preventScroll: true });
  });
}
if ($("gradientPosition")) $("gradientPosition").onchange = () => {
  const input = $("gradientPosition");
  const position = Number(input.value);
  if (!input.value || !Number.isInteger(position) || position < 0 || position > 100 || !moveGradientStop(gradientDraft.selected, position)) {
    input.setCustomValidity("Choose an unused position from 0 to 100; 0 and 100 are the same point.");
    input.reportValidity();
    input.setCustomValidity("");
    input.value = gradientDraft.selected.position;
  }
};
if ($("gradientRedistribute")) $("gradientRedistribute").onclick = () => {
  const stops = [...gradientDraft.stops].sort((a, b) => (a.position % 100) - (b.position % 100));
  stops.forEach((stop, i) => { stop.position = Math.round(i * 100 / stops.length); });
  paintGradientEditor();
};
if ($("gradientAdd")) $("gradientAdd").onclick = () => {
  const ordered = [...gradientDraft.stops].sort((a, b) => (a.position % 100) - (b.position % 100));
  let start = 0, gap = 0;
  ordered.forEach((stop, i) => {
    const next = ordered[(i + 1) % ordered.length].position % 100 + (i === ordered.length - 1 ? 100 : 0);
    const position = stop.position % 100;
    if (next - position > gap) { start = position; gap = next - position; }
  });
  const position = (start + Math.floor(gap / 2)) % 100;
  const stops = [...gradientDraft.stops].sort((a, b) => a.position - b.position);
  const color = normalizeHexColor(rgbToHex(...gradientRgb({ stops }, Math.floor(position * 1536 / 100))));
  const stop = { position, color };
  gradientDraft.stops.push(stop);
  drawGradientStops();
  selectGradientStop(stop);
  $("gradientTrack").lastElementChild.focus();
};
if ($("gradientRemove")) $("gradientRemove").onclick = () => {
  const stops = gradientDraft.stops;
  const index = stops.indexOf(gradientDraft.selected);
  stops.splice(index, 1);
  const selected = stops[index % stops.length];
  drawGradientStops();
  selectGradientStop(selected);
  [...$("gradientTrack").children].find(button => button.gradientStop === selected)?.focus();
};
if ($("gradientCancel")) $("gradientCancel").onclick = () => $("gradientDialog").close();
if ($("gradientApply")) $("gradientApply").onclick = () => {
  if (!readColorHex()) return;
  gradientDraft.selected.color = $("colorHex").value;
  const control = gradientDraft.control;
  control.stops = gradientDraft.stops.map(stop => ({ ...stop })).sort((a, b) => a.position - b.position);
  paintGradientSummary(control);
  $("gradientDialog").close();
  return sendLiveNow({ strict: true });
};

if ($("resume")) {
  $("resume").onclick = () => action(
    async () => {
      await api("/api/live", "POST", { action: "resume_schedule" });
      editingPreset = null;
      lastSentLive = null;
    },
    { trigger: $("resume"), successText: "Resumed Schedule" }
  );
}

// Live controls apply immediately to the Device
brightnessControl = wireRangeSlider({
  range: $("brightnessRange"),
  number: $("brightness"),
  valueText: val => `${val} of 100`
});

speedControl = wireRangeSlider({
  range: $("animationSpeedRange"),
  number: $("animationSpeed"),
  valueText: val => `${val} of 100`
});

if ($("animationId")) {
  $("animationId").onchange = () => {
    const def = findAnimationDef($("animationId").value);
    if (!def) return;
    const defaults = defaultAnimationConfig(def);
    renderParamFields(def, defaults.params);
    return sendLiveNow({ strict: true });
  };
}

if ($("openSavePreset")) $("openSavePreset").onclick = () => openInlineSavePreset();
if ($("updatePreset")) $("updatePreset").onclick = () => saveCurrentToPreset(editingPreset, $("updatePreset"), true);
if ($("saveName")) $("saveName").oninput = () => updateSavePresetButtonLabel();
if ($("saveInlineForm")) {
  $("saveInlineForm").onsubmit = e => {
    e.preventDefault();
    return saveCurrentToPreset($("saveName").value, $("savePreset"));
  };
}

if ($("renameForm")) {
  $("renameForm").onsubmit = e => { e.preventDefault(); return submitRename(); };
}

if ($("putRuleForm")) {
  $("putRuleForm").onsubmit = e => { e.preventDefault(); return putScheduleRule(); };
}
if ($("cancelRuleEdit")) $("cancelRuleEdit").onclick = () => cancelScheduleEdit();

if ($("defaultPresetForm")) {
  $("defaultPresetForm").onsubmit = e => { e.preventDefault(); return saveDefaultPreset(); };
}

if ($("bedroom")) $("bedroom").onclick = () => loadEditor("/api/template/bedroom", "Bedroom reference");
if ($("living")) $("living").onclick = () => loadEditor("/api/template/living-room", "Living room reference");
if ($("load")) $("load").onclick = () => loadEditor("/api/config", "Saved configuration");
if ($("import")) $("import").onclick = () => importConfig();
if ($("export")) {
  $("export").onclick = async () => {
    try {
      const data = await api("/api/config");
      const link = document.createElement("a");
      link.href = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }));
      link.download = "device-config.json";
      link.click();
      URL.revokeObjectURL(link.href);
      notice("Downloaded redacted configuration", "ok");
    } catch (error) {
      notice(error.message, "error");
    }
  };
}
if ($("firmware")) $("firmware").onchange = () => checkFirmwareFile();
if ($("upload")) $("upload").onclick = () => uploadFirmware();
if ($("reboot")) $("reboot").onclick = () => rebootDevice();

document.addEventListener("visibilitychange", () => {
  if (document.hidden) stopPreviewLoop();
  else renderClockPreview();
});

refresh().catch(error => notice(error.message, "error"));
setInterval(() => {
  if (!document.hidden) refresh().catch(() => {});
}, 5000);
