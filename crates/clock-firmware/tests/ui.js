"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

const elements = new Map();
function element(id) {
  if (!elements.has(id)) {
    elements.set(id, {
      value: "", textContent: "", min: "", max: "", disabled: false,
      files: [], options: [], children: [], checked: false,
      append(child) { this.children.push(child); },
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
  presets: [], schedule: []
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
  assert(element("status").children.some(child => child.textContent.includes("NTP succeeded: no")));
  const fetchesAfterFirst = configFetches;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst);
  status.config_epoch = 2;
  await vm.runInContext("refresh()", context);
  assert.equal(configFetches, fetchesAfterFirst + 1);

  await element("putPreset").onclick();
  assert.equal(requests.length, 0);
  assert.equal(element("notice").textContent, "Enter a Brightness value");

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

  element("colorHex").value = "6600ff";
  element("colorHex").oninput();
  assert.equal(element("color").value, "#6600ff");
  element("brightness").value = "100";
  element("brightness").min = "2";
  element("brightness").max = "100";
  await element("apply").onclick();
  assert.equal(element("colorHex").value, "#6600FF");
  assert.deepEqual(requests, [{
    path: "/api/live",
    method: "POST",
    body: { action: "ad_hoc", brightness: 100, animation: { type: "solid", color: "#6600FF" } }
  }]);
  console.log("UI behavior checks passed");
})().catch(error => { console.error(error); process.exitCode = 1; });
