"use strict";

const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

test("save updates the edited Preset while save as can create another", async () => {
  const elements = new Map();
  function element(id = "") {
    const find = node => node.id === id ? node : (node.children || []).map(find).find(Boolean);
    for (const root of elements.values()) {
      const found = find(root);
      if (found) return found;
    }
    if (!elements.has(id)) {
      elements.set(id, {
        id, value: "", textContent: "", min: "", max: "", disabled: false, hidden: false,
        dataset: {}, style: { setProperty() {} }, options: [], children: [],
        setAttribute() {}, append(...nodes) { this.children.push(...nodes); },
        replaceChildren() { this.children = []; this.options = []; },
        add(option) { this.options.push(option); },
        focus() {}
      });
    }
    return elements.get(id);
  }
  const animation = { id: "solid", speed: 50, params: { color: "#FF0000" } };
  const status = {
    brightness: 20, animation, active_preset: "Night", config_epoch: 1, local_time: "10:42",
    schedule: { override: false, rule_count: 0 }, firmware: {}, display: { configured: true }, faults: {}
  };
  const config = {
    default_brightness: 20, default_animation: animation, strip: {},
    presets: [{ name: "Night", brightness: 20, animation }],
    schedule: []
  };
  const requests = [];
  let deletePath;
  let failLive = false;
  let configGate = null;
  let liveGate = null;
  let liveStarted = null;
  const context = vm.createContext({
    document: {
      getElementById: id => id === "clockSvg" ? null : element(id),
      createElement: () => element(Symbol()),
      querySelector: () => null,
      querySelectorAll: () => [],
      addEventListener() {},
      hidden: false
    },
    Option: class { constructor(label, value) { this.label = label; this.value = value; } },
    setInterval() {},
    setTimeout() {}, clearTimeout() {},
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
    addEventListener() {},
    fetch: async (path, options) => {
      if (path === "/api/config" && configGate) await configGate;
      if (options.method === "POST") {
        const body = JSON.parse(options.body);
        requests.push(body);
        if (body.action === "ad_hoc" && liveGate) {
          liveStarted();
          await liveGate;
        }
        if (body.action === "ad_hoc" && failLive) return { ok: false, json: async () => ({ error: "live failed" }) };
        if (body.action === "ad_hoc") Object.assign(status, { active_preset: null, brightness: body.brightness, animation: body.animation });
        if (body.action === "save_to_preset") {
          const preset = config.presets.find(p => p.name.toLowerCase() === body.name.toLowerCase());
          if (preset) Object.assign(preset, { brightness: status.brightness, animation: status.animation });
          else config.presets.push({ name: body.name, brightness: status.brightness, animation: status.animation });
          status.active_preset = body.name;
          status.config_epoch++;
        }
        if (body.action === "delete") {
          deletePath = path;
          config.presets = config.presets.filter(p => p.name.toLowerCase() !== body.name.toLowerCase());
          if (status.active_preset?.toLowerCase() === body.name.toLowerCase()) status.active_preset = null;
          status.config_epoch++;
        }
      }
      const data = path === "/api/status" ? status : path === "/api/animations"
        ? [{ id: "solid", name: "Solid", params: [{ key: "color", label: "Color", type: "color", default: "#FF0000" }] }]
        : path === "/api/palettes" ? [{ id: "fire", name: "Fire", gradient: { stops: [
          { position: 0, color: "#FF0000" }, { position: 50, color: "#FFFF00" }
        ] } }] : config;
      return { ok: true, json: async () => JSON.parse(JSON.stringify(data)) };
    }
  });
  vm.runInContext(fs.readFileSync("crates/clock-firmware/assets/app.js", "utf8"), context);
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").hidden, false);
  assert.equal(element("updatePreset").textContent, "Save Night");

  element("brightness").value = "35";
  await vm.runInContext("sendLiveNow({strict:true})", context);
  vm.runInContext("liveDirtyUntil = 0", context);
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").hidden, false);
  assert.equal(element("updatePreset").textContent, "Save Night");
  requests.length = 0;
  await element("updatePreset").onclick();
  assert.deepEqual(requests.map(r => r.action), ["ad_hoc", "save_to_preset"]);
  assert.deepEqual(requests[1], { action: "save_to_preset", name: "Night", overwrite: true });
  assert.equal(config.presets[0].brightness, 35);

  let releaseConfig;
  configGate = new Promise(resolve => { releaseConfig = resolve; });
  requests.length = 0;
  const pendingSave = element("updatePreset").onclick();
  assert.equal(element("updatePreset").disabled, true);
  assert.equal(await element("updatePreset").onclick(), false);
  releaseConfig();
  await pendingSave;
  configGate = null;
  assert.equal(requests.filter(r => r.action === "save_to_preset").length, 1);

  let releaseLive;
  liveGate = new Promise(resolve => { releaseLive = resolve; });
  const started = new Promise(resolve => { liveStarted = resolve; });
  requests.length = 0;
  const changingSave = element("updatePreset").onclick();
  await started;
  vm.runInContext("editingPreset = null", context);
  releaseLive();
  await changingSave;
  liveGate = null;
  assert.equal(requests.some(r => r.action === "save_to_preset"), false);
  status.active_preset = "Night";
  vm.runInContext("liveDirtyUntil = 0", context);
  await vm.runInContext("refresh()", context);

  requests.length = 0;
  failLive = true;
  await element("updatePreset").onclick();
  assert.deepEqual(requests.map(r => r.action), ["ad_hoc"]);
  failLive = false;

  element("openSavePreset").onclick();
  assert.equal(element("saveName").value, "");
  assert.equal(element("presetActions").hidden, true);
  element("saveName").value = "Evening";
  requests.length = 0;
  await element("saveInlineForm").onsubmit({ preventDefault() {} });
  assert.deepEqual(requests[1], { action: "save_to_preset", name: "Evening", overwrite: false });
  assert.equal(config.presets.length, 2);
  assert.equal(element("updatePreset").textContent, "Save Evening");
  assert.equal(element("presetActions").hidden, false);

  config.presets = config.presets.filter(p => p.name !== "Evening");
  requests.length = 0;
  await element("updatePreset").onclick();
  assert.equal(requests.length, 0);
  assert.match(element("notice").textContent, /no longer exists/);
  status.config_epoch++;
  status.active_preset = null;
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").hidden, true);

  status.active_preset = null;
  status.brightness = 70;
  vm.runInContext("liveDirtyUntil = 0", context);
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").hidden, true);

  status.active_preset = "Night";
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").textContent, "Save Night");
  status.firmware = { pending_verify: true };
  await vm.runInContext("refresh()", context);
  assert.equal(element("updatePreset").disabled, true);

  function findElement(node, matches) {
    if (matches(node)) return node;
    return (node.children || []).map(child => findElement(child, matches)).find(Boolean);
  }
  const deleteButton = () => findElement(element("presets"), node => node.type === "button" && node.textContent === "Delete");
  assert.equal(deleteButton().disabled, true);
  status.firmware = {};
  await vm.runInContext("refresh()", context);
  assert.equal(deleteButton().disabled, false);
  config.default_preset = "Night";
  await vm.runInContext("refresh(true)", context);
  assert.equal(deleteButton().disabled, true);
  config.default_preset = null;
  config.schedule = [{ start_minute: 0, preset: "Night" }];
  await vm.runInContext("refresh(true)", context);
  assert.equal(deleteButton().disabled, true);
  config.schedule = [];
  await vm.runInContext("refresh(true)", context);
  assert.equal(deleteButton().disabled, false);
  requests.length = 0;
  const brightness = status.brightness;
  element("confirmDialog").showModal = function () {
    assert.match(element("confirmMessage").textContent, /remain live as ad-hoc/);
    this.returnValue = "confirm";
    this.onclose();
  };
  await deleteButton().onclick();
  assert.equal(deletePath, "/api/presets");
  assert.deepEqual(requests, [{ action: "delete", name: "Night" }]);
  assert(findElement(element("status"), node => node.textContent === "Ad-hoc"));
  assert(findElement(element("status"), node => node.textContent === String(brightness)));
  assert.equal(element("updatePreset").hidden, true);
});
