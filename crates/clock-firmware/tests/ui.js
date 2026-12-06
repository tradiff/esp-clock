"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const elements = new Map();
function makeMockEl(id = "") {
  const dataset = {};
  const el = {
    id,
    value: "", textContent: "", min: "", max: "", disabled: false,
    files: [], options: [], children: [], checked: false, hidden: false,
    attrs: {}, style: { setProperty(k, v) { this[k] = v; } },
    setAttribute(name, value) { this.attrs[name] = value; },
    getAttribute(name) { return this.attrs[name]; },
    append(...nodes) {
      this.children.push(...nodes);
      const text = nodes.map(n => (typeof n === "string" ? n : n?.textContent || "")).join("");
      if (text) this.textContent = `${this.textContent || ""}${text}`;
    },
    replaceChildren() { this.options = []; this.children = []; },
    add(option) { this.options.push(option); }
  };
  // Real browser DOM elements expose `dataset` as a getter-only property.
  Object.defineProperty(el, "dataset", { get: () => dataset, enumerable: true });
  return el;
}
function element(id) {
  if (!elements.has(id)) {
    elements.set(id, makeMockEl(id));
    if (id === "colorDialog") {
      elements.get(id).showModal = function () { this.open = true; };
      elements.get(id).close = function () { this.open = false; };
    }
  }
  return elements.get(id);
}

const animations = [
  {
    id: "solid",
    name: "Solid",
    params: [
      { key: "color", label: "Color", type: "color", default: "#FF0000" }
    ]
  },
  {
    id: "color_loop",
    name: "Color loop",
    params: [
      { key: "spread", label: "Spread", type: "integer", min: 0, max: 100, default: 0 },
      { key: "direction", label: "Direction", type: "enum", default: 0, options: [
        { value: 0, label: "Right" }, { value: 1, label: "Left" },
        { value: 2, label: "Up" }, { value: 3, label: "Down" }
      ] },
      { key: "colors", label: "Colors", type: "gradient", default: { stops: [
        { position: 0, color: "#FF0000" }, { position: 17, color: "#FFFF00" },
        { position: 33, color: "#00FF00" }, { position: 50, color: "#00FFFF" },
        { position: 67, color: "#0000FF" }, { position: 83, color: "#FF00FF" }
      ] } }
    ]
  },
  {
    id: "wipe",
    name: "Wipe",
    params: [
      { key: "color_a", label: "Color A", type: "color", default: "#FF0000" },
      { key: "color_b", label: "Color B", type: "color", default: "#0000FF" },
      { key: "direction", label: "Direction", type: "enum", default: 0, options: [
        { value: 0, label: "Right" }, { value: 1, label: "Left" },
        { value: 2, label: "Up" }, { value: 3, label: "Down" }
      ] }
    ]
  }
];

const status = {
  hostname: "device", config_epoch: 1, local_time: "10:42", time_source: "ntp",
  ntp_succeeded: false, last_ntp_age_seconds: null,
  wifi: { connected: false, disconnected_seconds: 0 },
  brightness: 20, animation: { id: "solid", speed: 50, params: { color: "#FF0000" } }, active_preset: null,
  schedule: { next_boundary_utc: null, rule_count: 0, override: false },
  firmware: {}, faults: {}, display: { configured: true }
};
const config = {
  minimum_brightness: 2, default_brightness: 20, calibrated_ceiling: 100,
  strip: { color_gamma_tenths: 28 },
  default_animation: { id: "solid", speed: 50, params: { color: "#FF0000" } },
  presets: [
    { name: "Night Red", brightness: 6, animation: { id: "solid", speed: 50, params: { color: "#FF0000" } } }
  ],
  schedule: [
    { start_minute: 1320, preset: "Night Red" }
  ]
};
const requests = [];
let configFetches = 0;
let catalogFetches = 0;
let request;
class Request {
  constructor() { request = this; this.upload = {}; }
  open() {}
  setRequestHeader() {}
  send() {}
}
const context = vm.createContext({
  document: {
    getElementById: element,
    createElement: () => makeMockEl(),
    hidden: false
  },
  Option: class { constructor(label, value) { this.label = label; this.value = value; } },
  fetch: async (path, options) => {
    if (options.method !== "GET") {
      requests.push({ path, method: options.method, body: JSON.parse(options.body) });
    } else if (path === "/api/config") {
      configFetches++;
    } else if (path === "/api/animations") {
      catalogFetches++;
    }
    const payload = path === "/api/status"
      ? status
      : path === "/api/animations"
        ? animations
        : config;
    return { ok: true, json: async () => payload };
  },
  XMLHttpRequest: Request,
  setInterval() {}
});
vm.runInContext(fs.readFileSync("crates/clock-firmware/assets/app.js", "utf8"), context);

function findParamInput(key) {
  for (const row of element("animationParams").children) {
    for (const child of row.children) {
      if (child.dataset?.paramKey === key) return child;
      for (const nested of child.children || []) {
        if (nested.dataset?.paramKey === key) return nested;
      }
    }
  }
  return null;
}

function findParamRange(key) {
  for (const row of element("animationParams").children) {
    for (const child of row.children) {
      if (child.dataset?.paramRange === key) return child;
      for (const nested of child.children || []) {
        if (nested.dataset?.paramRange === key) return nested;
      }
    }
  }
  return null;
}

function findEnumInputs(key) {
  return element("animationParams").children.flatMap(row =>
    row.children.flatMap(child => (child.children || []).flatMap(label => label.children || []))
  ).filter(input => input.type === "radio" && input.name === `param_${key}`);
}

(async () => {
  await vm.runInContext("refresh()", context);
  assert.equal(catalogFetches, 1);
  assert.equal(element("brightness").value, 20);
  assert.equal(element("brightnessRange").value, 20);
  assert(element("status").children.some(child => child.textContent === "Brightness20"));
  assert.equal(element("animationId").value, "solid");
  assert.equal(element("speedBlock").hidden, false);
  assert(element("systemDetails").children.some(child => child.textContent.includes("Not yet synced")));
  assert.equal(
    element("presets").children[0].children[0].children[1].children[1].textContent,
    "Solid · speed 50 · #FF0000 · Brightness 6"
  );
  assert(element("schedule").children[0].textContent.includes("Brightness 6"));
  // The preview uses the Device's color gamma, but not on the fault colon.
  const segment = makeMockEl();
  segment.setAttribute("data-digit", "1");
  segment.setAttribute("data-seg", "0");
  const colon = makeMockEl();
  colon.setAttribute("data-colon", "0");
  element("clockSvg").querySelectorAll = selector =>
    selector === "[data-digit]" ? [segment] : [colon];
  const savedAnimation = status.animation;
  status.animation = { id: "solid", speed: 50, params: { color: "#6600FF" } };
  vm.runInContext("paintClockPreview(0)", context);
  assert.equal(segment.style.fill.toLowerCase(), "#1400ff");
  assert.equal(colon.style.fill.toLowerCase(), "#1400ff");
  config.strip.color_gamma_tenths = 10;
  vm.runInContext("paintClockPreview(0)", context);
  assert.equal(segment.style.fill.toLowerCase(), "#6600ff");
  config.strip.color_gamma_tenths = 28;
  status.animation = { id: "color_loop", speed: 50, params: { spread: 0, direction: 0, colors: { stops: [
    { position: 0, color: "#FF0000" }, { position: 17, color: "#FFFF00" },
    { position: 33, color: "#00FF00" }, { position: 50, color: "#00FFFF" },
    { position: 67, color: "#0000FF" }, { position: 83, color: "#FF00FF" }
  ] } } };
  vm.runInContext("paintClockPreview(25500)", context);
  assert.equal(segment.style.fill.toLowerCase(), "#ff1300");
  status.faults.stale_ntp = true;
  vm.runInContext("paintClockPreview(0)", context);
  assert.equal(colon.attrs.class, "seg seg-fault");
  assert.equal(colon.style.fill, "");
  status.faults.stale_ntp = false;
  status.animation = savedAnimation;
  delete element("clockSvg").querySelectorAll;
  // The preview traces the colon between the hour and minute digits.
  const colonPreview = vm.runInContext(`(() => {
    const animation = { params: { base_color: "#0000FF", chase_color: "#FF0000", tail: 25 } };
    const glyphs = [null, 9, 0, 9];
    const top = PREVIEW_RENDERERS.digit_chase(animation, 122000, glyphs, true);
    const bottom = PREVIEW_RENDERERS.digit_chase(animation, 140000, glyphs, true);
    return [top({colonDot: 0}), top({colonDot: 1}), bottom({colonDot: 1})];
  })()`, context);
  assert.notEqual(colonPreview[0].toLowerCase(), "#0000ff");
  assert.equal(colonPreview[1].toLowerCase(), "#0000ff");
  assert.notEqual(colonPreview[2].toLowerCase(), "#0000ff");
  const eightPreview = vm.runInContext(`(() => {
    const animation = { params: { base_color: "#0000FF", chase_color: "#FF0000", tail: 10 } };
    const glyphs = [null, 9, 0, 8];
    return [0, 1, 6, 4, 3, 2, 6, 5].map((seg, step) =>
      PREVIEW_RENDERERS.digit_chase(animation, (14 + step) * 18000 + 14000, glyphs, true)({digit: 3, seg})
    );
  })()`, context);
  for (const color of eightPreview) assert.notEqual(color.toLowerCase(), "#0000ff");
  const overlappingG = vm.runInContext(`PREVIEW_RENDERERS.digit_chase(
    { params: { base_color: "#0000FF", chase_color: "#FF0000", tail: 90 } },
    20 * 18000 + 14000, [null, 9, 0, 8], true
  )({ digit: 3, seg: 6 })`, context);
  assert(parseInt(overlappingG.slice(1, 3), 16) > 230);

  // Brightness is sent and displayed directly on the 1–100 scale.
  config.calibrated_ceiling = 255;
  status.brightness = 3;
  await vm.runInContext("refresh(true)", context);
  assert.equal(element("brightness").value, 3);
  assert.equal(vm.runInContext("brightnessText(1)", context), "1");
  assert.equal(vm.runInContext("brightnessText(100)", context), "100");
  assert.equal(vm.runInContext("brightnessText(101)", context), "—");
  const preservedColor = findParamInput("color");
  preservedColor.onclick();
  element("colorHex").value = "#00FF00";
  await element("colorForm").onsubmit({ preventDefault() {} });
  assert.equal(requests[0].body.brightness, 3);
  requests.length = 0;
  element("brightness").value = "1";
  await element("brightness").onchange();
  assert.equal(requests[0].body.brightness, 1);
  requests.length = 0;
  element("brightnessRange").value = "100";
  await element("brightnessRange").oninput();
  assert.equal(requests[0].body.brightness, 100);
  requests.length = 0;
  config.minimum_brightness = 20;
  config.calibrated_ceiling = 80;
  assert.equal(vm.runInContext("currentLivePayload({strict:true}).brightness", context), 100);
  config.minimum_brightness = 2;
  config.calibrated_ceiling = 100;
  status.brightness = 20;
  status.animation = savedAnimation;
  vm.runInContext("liveDirtyUntil = 0", context);
  await vm.runInContext("refresh(true)", context);
  requests.length = 0;

  // Solid accepts and preserves Speed even though its color does not change.
  element("animationSpeedRange").value = "73";
  await element("animationSpeedRange").oninput();
  assert.equal(requests[0].body.animation.speed, 73);
  assert.equal(element("animationSpeed").value, "73");
  assert(vm.runInContext('animationText(lastStatus.animation)', context).includes("speed 73"));
  requests.length = 0;
  element("animationSpeedRange").value = "50";
  await element("animationSpeedRange").oninput();
  requests.length = 0;

  const fetchesAfterFirst = configFetches;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst);
  assert.equal(catalogFetches, 1);
  status.config_epoch = 2;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst + 1);

  element("brightness").value = "100";
  element("brightness").min = "1";
  element("brightness").max = "100";
  const colorInput = findParamInput("color");
  assert(colorInput);
  colorInput.onclick();
  element("colorHex").value = "330080";
  await vm.runInContext("refresh()", context);
  assert.equal(findParamInput("color"), colorInput);
  assert.equal(requests.length, 0);
  await element("colorForm").onsubmit({ preventDefault() {} });
  assert.equal(colorInput.value, "#6600FF");
  assert.deepEqual(requests, [{
    path: "/api/live",
    method: "POST",
    body: {
      action: "ad_hoc",
      brightness: 100,
      animation: { id: "solid", speed: 50, params: { color: "#6600FF" } }
    }
  }]);
  colorInput.onclick();
  element("colorHue").value = "240";
  element("colorHue").oninput();
  element("colorSaturation").value = "0";
  element("colorSaturation").oninput();
  assert.equal(element("colorHex").value, "#FFFFFF");
  element("colorSaturation").value = "100";
  element("colorSaturation").oninput();
  assert.equal(element("colorHex").value, "#0000FF");
  element("colorHex").value = "#000000";
  element("colorHex").onchange();
  assert.equal(element("colorHex").value, "#FFFFFF");
  element("colorCancel").onclick();
  assert.equal(colorInput.value, "#6600FF");
  assert.equal(requests.length, 1);
  colorInput.onclick();
  element("colorHex").value = "bad";
  await element("colorForm").onsubmit({ preventDefault() {} });
  assert.equal(element("colorDialog").open, true);
  assert.equal(element("colorError").hidden, false);
  assert.equal(requests.length, 1);
  element("colorCancel").onclick();

  // Out-of-bounds brightness is rejected on change instead of silently clamped
  element("brightness").value = "150";
  await element("brightness").onchange();
  assert.equal(requests.length, 1);
  assert(element("liveError").textContent.includes("between 1 and 100"));
  assert.equal(element("liveError").hidden, false);
  assert.equal(element("notice").attrs.role, "alert");
  assert.equal(element("toast").dataset.tone, "error");

  // Integer parameters still use sliders.
  requests.length = 0;
  element("brightness").value = "50";
  element("animationId").value = "color_loop";
  await element("animationId").onchange();
  const spreadRange = findParamRange("spread");
  const spreadInput = findParamInput("spread");
  assert(spreadRange && spreadRange.type === "range");
  assert(spreadInput && spreadInput.type === "number");
  spreadRange.value = "7";
  await spreadRange.oninput();
  assert.equal(spreadInput.value, "7");
  assert.equal(requests[1].body.animation.params.spread, 7);
  assert.equal(requests[1].body.animation.params.direction, 0);

  // Switching to Wipe shows speed slider, renders 3 params with defaults, and posts ad_hoc
  requests.length = 0;
  element("brightness").value = "50";
  element("animationId").value = "wipe";
  await element("animationId").onchange();
  assert.equal(element("speedBlock").hidden, false);
  assert.equal(element("animationSpeed").value, 50);
  assert.equal(element("animationSpeedRange").value, 50);
  assert.equal(element("animationParams").children.length, 3);
  assert.deepEqual(requests, [{
    path: "/api/live",
    method: "POST",
    body: {
      action: "ad_hoc",
      brightness: 50,
      animation: {
        id: "wipe",
        speed: 50,
        params: { color_a: "#FF0000", color_b: "#0000FF", direction: 0 }
      }
    }
  }]);

  // Speed slider and integer param updates work and reject out-of-range integers
  requests.length = 0;
  element("animationSpeedRange").value = "72";
  await element("animationSpeedRange").oninput();
  assert.equal(element("animationSpeed").value, "72");
  assert.equal(requests[0].body.animation.speed, 72);

  // Enum parameters use a single-choice group and preserve the numeric API value.
  requests.length = 0;
  vm.runInContext(`syncAnimationForm({
    id: "wipe", speed: 72, params: { color_a: "#FF0000", color_b: "#0000FF", direction: 3 }
  })`, context);
  assert.deepEqual(findEnumInputs("direction").map(input => input.checked), [false, false, false, true]);
  vm.runInContext(`syncAnimationForm({
    id: "wipe", speed: 72, params: { color_a: "#FF0000", color_b: "#0000FF", direction: 0 }
  })`, context);
  const directions = findEnumInputs("direction");
  assert.equal(directions.length, 4);
  assert.deepEqual(directions.map(input => input.checked), [true, false, false, false]);
  directions[0].checked = false;
  directions[1].checked = true;
  await directions[1].onchange();
  assert.equal(requests[0].body.animation.params.direction, 1);
  assert(vm.runInContext('animationText(lastStatus.animation)', context).includes("Left"));

  requests.length = 0;
  directions[1].checked = false;
  assert.equal(await vm.runInContext('sendLiveNow({strict:true})', context), false);
  assert.equal(requests.length, 0);
  assert.equal(element("liveError").hidden, false);
  directions[2].checked = true;
  await directions[2].onchange();
  assert.equal(element("liveError").hidden, true);
  assert.equal(requests[0].body.animation.params.direction, 2);

  // Inline Save as Preset: new name sends overwrite: false; existing name switches label to Overwrite and sends overwrite: true
  requests.length = 0;
  element("openSavePreset").onclick();
  assert.equal(element("saveInlineForm").hidden, false);
  element("saveName").value = "Evening Wipe";
  element("saveName").oninput();
  assert.equal(element("savePreset").textContent, "Save");
  await element("savePreset").onclick();
  assert.deepEqual(requests, [
    {
      path: "/api/live",
      method: "POST",
      body: {
        action: "ad_hoc",
        brightness: 50,
        animation: {
          id: "wipe",
          speed: 72,
          params: { color_a: "#FF0000", color_b: "#0000FF", direction: 2 }
        }
      }
    },
    {
      path: "/api/live",
      method: "POST",
      body: { action: "save_to_preset", name: "Evening Wipe", overwrite: false }
    }
  ]);
  assert.equal(element("saveInlineForm").hidden, true);

  requests.length = 0;
  element("openSavePreset").onclick();
  element("saveName").value = "night red";
  element("saveName").oninput();
  assert.equal(element("savePreset").textContent, "Overwrite");
  await element("savePreset").onclick();
  assert.equal(requests[1].body.action, "save_to_preset");
  assert.equal(requests[1].body.name, "night red");
  assert.equal(requests[1].body.overwrite, true);

  // OTA upload behavior
  element("firmware").files = [{}];
  element("upload").onclick();
  assert.equal(element("upload").disabled, true);
  request.status = 400;
  request.responseText = '{"error":"invalid image"}';
  request.onload();
  request.onloadend();
  assert.equal(element("uploadStatus").textContent, "Update failed: invalid image");
  assert.equal(element("upload").disabled, false);
  element("upload").onclick();
  request.onerror();
  request.onloadend();
  assert.equal(element("uploadStatus").textContent, "Upload failed");
  assert.equal(element("upload").disabled, false);

  // Recovery firmware filename is blocked client-side before OTA upload
  element("firmware").files = [{ name: "fullrecovery.bin", size: 4194304 }];
  element("upload").onclick();
  assert.equal(element("upload").disabled, false);
  assert(element("firmwareWarn").textContent.includes("fullrecovery.bin"));
  assert.equal(element("firmwareWarn").hidden, false);

  // Schedule edit shows Cancel, updates the rule cleanly, and Cancel exits edit mode
  const schedActions = element("schedule").children[0].children[1];
  assert.equal(schedActions.children[1].textContent, "Delete");
  schedActions.children[0].onclick();
  assert.equal(element("ruleTime").value, "22:00");
  assert.equal(element("putRule").textContent, "Save rule");
  assert.equal(element("cancelRuleEdit").hidden, false);
  element("cancelRuleEdit").onclick();
  assert.equal(element("ruleTime").value, "");
  assert.equal(element("putRule").textContent, "Add rule");
  assert.equal(element("cancelRuleEdit").hidden, true);

  // Editing a rule's start time replaces the original rule instead of duplicating it
  requests.length = 0;
  schedActions.children[0].onclick();
  element("ruleTime").value = "22:30";
  element("rulePreset").value = "Night Red";
  await element("putRule").onclick();
  assert.equal(requests.length, 1);
  assert.equal(requests[0].path, "/api/config");
  assert.deepEqual(requests[0].body.schedule, [{ start_minute: 1350, preset: "Night Red" }]);
  assert.equal(element("cancelRuleEdit").hidden, true);

  // Pending OTA verification disables write actions
  status.firmware = { pending_verify: true, ota_state_known: true, boot_health: "checking" };
  await vm.runInContext("refresh()", context);
  assert.equal(element("openSavePreset").disabled, true);
  assert.equal(element("savePreset").disabled, true);
  assert.equal(element("import").disabled, true);

  console.log("UI behavior checks passed");
})().catch(error => { console.error(error); process.exitCode = 1; });
