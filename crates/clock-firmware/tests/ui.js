"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const elements = new Map();
function element(id) {
  if (!elements.has(id)) {
    elements.set(id, {
      value: "", textContent: "", min: "", max: "", disabled: false,
      files: [], options: [], children: [], checked: false, hidden: false,
      dataset: {}, attrs: {},
      setAttribute(name, value) { this.attrs[name] = value; },
      append(...nodes) { this.children.push(...nodes); },
      replaceChildren() { this.options = []; this.children = []; },
      add(option) { this.options.push(option); }
    });
  }
  return elements.get(id);
}

const status = {
  hostname: "device", config_epoch: 1, local_time: null, time_source: "untrustworthy",
  ntp_succeeded: false, last_ntp_age_seconds: null,
  wifi: { connected: false, disconnected_seconds: 0 },
  brightness: null, animation: null, active_preset: null,
  schedule: { next_boundary_utc: null, rule_count: 0, override: false },
  firmware: {}, faults: {}, display: { configured: true }
};
const config = {
  minimum_brightness: 2, default_brightness: 20, calibrated_ceiling: 100,
  presets: [
    { name: "Night Red", brightness: 6, animation: { type: "solid", color: "#FF0000" } }
  ],
  schedule: [
    { start_minute: 1320, preset: "Night Red" }
  ]
};
const requests = [];
let configFetches = 0;
let request;
class Request {
  constructor() { request = this; this.upload = {}; }
  open() {}
  setRequestHeader() {}
  send() {}
}
const context = vm.createContext({
  document: { getElementById: element, createElement: () => ({}), hidden: false },
  Option: class { constructor(label, value) { this.label = label; this.value = value; } },
  fetch: async (path, options) => {
    if (options.method !== "GET") {
      requests.push({ path, method: options.method, body: JSON.parse(options.body) });
    } else if (path === "/api/config") {
      configFetches++;
    }
    return { ok: true, json: async () => path === "/api/status" ? status : config };
  },
  XMLHttpRequest: Request,
  setInterval() {}
});
vm.runInContext(fs.readFileSync("crates/clock-firmware/assets/app.js", "utf8"), context);

(async () => {
  await vm.runInContext("refresh()", context);
  assert.equal(element("brightness").value, 20);
  assert.equal(element("brightnessRange").value, 20);
  assert(element("systemDetails").children.some(child => child.textContent.includes("Not yet synced")));
  const fetchesAfterFirst = configFetches;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst);
  status.config_epoch = 2;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst + 1);

  // Live hex input takes effect immediately and normalizes color
  element("brightness").value = "100";
  element("brightness").min = "2";
  element("brightness").max = "100";
  element("colorHex").value = "6600ff";
  await element("colorHex").oninput();
  assert.equal(element("color").value, "#6600ff");
  assert.equal(element("colorHex").value, "#6600FF");
  assert.deepEqual(requests, [{
    path: "/api/live",
    method: "POST",
    body: { action: "ad_hoc", brightness: 100, animation: { type: "solid", color: "#6600FF" } }
  }]);

  // Out-of-bounds brightness is rejected on change instead of silently clamped
  element("brightness").value = "150";
  await element("brightness").onchange();
  assert.equal(requests.length, 1);
  assert(element("notice").textContent.includes("calibrated ceiling"));
  assert.equal(element("notice").attrs.role, "alert");
  assert.equal(element("toast").dataset.tone, "error");

  // Save as Preset flow: dialog lists existing presets to overwrite and supports entering a new name
  element("brightness").value = "50";
  element("openSavePreset").onclick();
  assert.equal(element("savePresetList").children.length, 1);
  assert.equal(element("saveOverwriteBlock").hidden, false);

  // Saving a new Preset sends live update then save_to_preset (overwrite: false)
  requests.length = 0;
  element("saveName").value = "Evening Purple";
  await element("savePreset").onclick();
  assert.deepEqual(requests, [
    {
      path: "/api/live",
      method: "POST",
      body: { action: "ad_hoc", brightness: 50, animation: { type: "solid", color: "#6600FF" } }
    },
    {
      path: "/api/live",
      method: "POST",
      body: { action: "save_to_preset", name: "Evening Purple", overwrite: false }
    }
  ]);

  // Overwriting an existing Preset from the Save as Preset popup sends overwrite: true
  requests.length = 0;
  const overwriteBtn = element("savePresetList").children[0].children[1].children[0];
  await overwriteBtn.onclick();
  assert.deepEqual(requests, [
    {
      path: "/api/live",
      method: "POST",
      body: { action: "ad_hoc", brightness: 50, animation: { type: "solid", color: "#6600FF" } }
    },
    {
      path: "/api/live",
      method: "POST",
      body: { action: "save_to_preset", name: "Night Red", overwrite: true }
    }
  ]);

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
