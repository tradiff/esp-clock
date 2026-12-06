const { test } = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const path = require("node:path");

function editor() {
  const context = vm.createContext({ $: () => null });
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../assets/pixels.js"), "utf8"), context);
  vm.runInContext(fs.readFileSync(path.join(__dirname, "../assets/mapping.js"), "utf8"), context);
  return context;
}

function strip() {
  let index = 0;
  return {
    pixel_count: 64, data_pin: 17,
    digits: Array.from({ length: 4 }, () => Object.fromEntries(
      ["a", "b", "c", "d", "e", "f", "g"].map(s => [s, [{ start: index, end: index++ }]])
    )),
    colon: [[{ start: 28, end: 28 }], [{ start: 29, end: 29 }]]
  };
}

test("mapping validates all groups, inclusive bounds, empties, and overlaps", () => {
  const { mappingProblem, mappingValue } = editor();
  const valid = mappingValue(strip());
  assert.equal(mappingProblem(valid, 64), null);
  const invalid = mutate => {
    const draft = structuredClone(valid);
    mutate(draft);
    return mappingProblem(draft, 64).message;
  };
  assert.match(invalid(d => d.digits[0].a.splice(0)), /needs 1–32 ranges/);
  assert.match(invalid(d => d.digits[0].a.push({ start: 28, end: 28 })), /Pixel 28/);
  for (const value of [null, -1, 0.5, 64]) {
    assert.match(invalid(d => { d.digits[0].a[0].start = value; }), /whole-number/);
  }
  assert.match(invalid(d => { d.colon[0][0].end = 64; }), /whole-number/);
  assert.match(invalid(d => { d.colon[0][0].end = -1; }), /whole-number/);
  assert.equal(invalid(d => { d.digits[0].a[0] = {start:29,end:28}; }).includes("already assigned"), true);
  const descending = structuredClone(valid);
  descending.digits[0].a[0] = {start:31,end:30};
  assert.equal(mappingProblem(descending, 64), null);
});

test("draft owns its ranges and change detection includes reversed direction", () => {
  const context = editor();
  context.config = { strip: strip() };
  context.config.strip.digits[0].a = [{start:30,end:31}];
  vm.runInContext(`
    mappingBase = JSON.parse(JSON.stringify(config.strip));
    mappingDraft = mappingValue(config.strip);
  `, context);
  assert.equal(context.mappingDirty(), false);
  assert.equal(context.mappingConflict(), false);
  vm.runInContext("[mappingDraft.digits[0].a[0].start, mappingDraft.digits[0].a[0].end] = [31, 30]", context);
  assert.equal(context.mappingDirty(), true);
  assert.equal(context.config.strip.digits[0].a[0].start, 30);
  const update = context.mappingUpdate();
  assert.equal(update.mapping.digits[0].a[0].start, 31);
  assert.equal(update.mapping.digits[0].a[0].end, 30);
  assert.equal(update.expected_strip.digits[0].a[0].start, 30);
  assert.deepEqual(Object.keys(update.mapping.digits[0].a[0]).sort(), ["end", "start"]);
  context.config.strip.data_pin = 16;
  assert.equal(context.mappingConflict(), true);
  assert.throws(() => context.mappingUpdate(), /saved mapping changed/);
});

test("validation identifies the group, range and endpoint to repair", () => {
  const { mappingProblem, mappingValue } = editor();
  const draft = mappingValue(strip());
  draft.digits[2].b.push({ start: 40, end: 64 });
  let problem = mappingProblem(draft, 64);
  assert.equal(problem.group, 15);
  assert.equal(problem.range, 1);
  assert.equal(problem.field, "end");
  assert.match(problem.message, /Digit 3, segment B, range 2/);
  draft.digits[2].b[1] = { start: 0, end: 0 };
  problem = mappingProblem(draft, 64);
  assert.equal(problem.group, 15);
  assert.equal(problem.range, 1);
  assert.match(problem.message, /already assigned/);
});

test("upper and lower colon segments own independent editable ranges", async () => {
  const context = modeEditor(async (_path, _method, body) => {
    context.sent = body;
    return {ok:true,elapsed_ms:0,remaining_ms:10000};
  });
  context.activeTab = "mapping";
  vm.runInContext(`
    mappingGroup = 28;
    mappingDraft.colon[0] = [{start:28,end:28},{start:30,end:31}];
    mappingGroup = 29;
  `, context);
  const groups = context.mappingGroups(context.mappingUpdate().mapping);
  assert.equal(groups.length, 30);
  assert.equal(groups[28].length, 2);
  assert.equal(groups[29].length, 1);
  assert.equal(groups[29][0].start, 29);
  await context.enterMappingMode();
  assert.equal(context.sent.group, 29);
  assert.equal(context.sent.range, 0);
  assert.equal(context.sent.update.mapping.colon[0].length, 2);
});

test("save payload includes only mapping and its expected strip, not unrelated settings", () => {
  const context = editor();
  context.config = { strip: strip(), presets: [{ name: "unchanged" }], calibrated_ceiling: 20 };
  vm.runInContext(`
    mappingBase = JSON.parse(JSON.stringify(config.strip));
    mappingDraft = mappingValue(config.strip);
    mappingDraft.digits[0].a.push({start: 63, end: 63});
  `, context);
  const update = context.mappingUpdate();
  assert.deepEqual(Object.keys(update).sort(), ["expected_strip", "mapping"]);
  assert.equal(update.mapping.digits[0].a.length, 2);
  assert.equal(context.config.strip.digits[0].a.length, 1);
});

test("preview dot matches Device index ordering, direction, cadence and wrap", () => {
  const { mappingDotIndex } = editor();
  const range = { start: 98, end: 101 };
  for (const [elapsed, expected] of [[0, 98], [299, 98], [300, 99], [900, 101], [1200, 98]]) {
    assert.equal(mappingDotIndex(range, elapsed), expected);
    assert.equal(mappingDotIndex({ start:range.end, end:range.start }, elapsed), 199 - expected);
  }
});

test("range reordering preserves selection, direction, other groups and save order", () => {
  const context = editor();
  context.config = { strip: strip() };
  context.renderMapping = () => {};
  vm.runInContext(`
    mappingBase = JSON.parse(JSON.stringify(config.strip));
    mappingDraft = mappingValue(config.strip);
    mappingDraft.digits[0].a = [
      {start:0,end:0}, {start:31,end:30}, {start:32,end:33}
    ];
    mappingRange = 1;
  `, context);
  const starts = () => Array.from(context.mappingUpdate().mapping.digits[0].a, range => range.start);
  context.moveMappingRange(1, -1);
  assert.deepEqual(starts(), [31, 0, 32]);
  assert.equal(vm.runInContext("mappingRange", context), 0);
  assert.equal(context.mappingUpdate().mapping.digits[0].a[0].end, 30);
  context.moveMappingRange(2, -1);
  assert.deepEqual(starts(), [31, 32, 0]);
  assert.equal(vm.runInContext("mappingRange", context), 0);
  context.moveMappingRange(0, 1);
  assert.deepEqual(starts(), [32, 31, 0]);
  assert.equal(vm.runInContext("mappingRange", context), 1);
  context.moveMappingRange(0, -1);
  context.moveMappingRange(2, 1);
  assert.deepEqual(starts(), [32, 31, 0]);
  assert.equal(context.mappingDirty(), true);
  assert.equal(context.config.strip.digits[0].a.length, 1);
  assert.equal(context.mappingUpdate().mapping.digits[0].b[0].start, 1);
});

function modeEditor(api) {
  const context = editor();
  const elements = new Map();
  context.$ = id => {
    if (!elements.has(id)) elements.set(id, {
      textContent: "", value: "range",
      setAttribute() {},
      classList: { toggle() {} }, querySelectorAll: () => []
    });
    return elements.get(id);
  };
  context.document = { hidden: false };
  context.activeTab = "control";
  context.offlineError = null;
  context.lastStatus = { firmware: {}, display: {} };
  context.config = { strip: strip() };
  context.crypto = require("node:crypto").webcrypto;
  context.requestAnimationFrame = () => 1;
  context.cancelAnimationFrame = () => {};
  context.notice = () => {};
  context.refresh = async () => {};
  context.renderBanners = () => {};
  context.api = api;
  context.clock = 0;
  vm.runInContext(`
    Date.now = () => clock;
    mappingBase = JSON.parse(JSON.stringify(config.strip));
    mappingDraft = mappingValue(config.strip);
  `, context);
  return context;
}

const flushRequests = () => new Promise(resolve => setImmediate(resolve));

test("adding a range counts every occupied Pixel in descending ranges", async () => {
  const context = modeEditor(async () => {});
  vm.runInContext(`
    mappingBase.pixel_count = 34;
    mappingDraft.digits[0].a.push({start:33,end:30});
  `, context);
  await assert.rejects(context.addMappingRange(), /All Pixels are assigned/);
});

test("selected-range tests switch between moving dot and all Pixels on Device and preview", async () => {
  const requests = [];
  const context = modeEditor(async (_path, _method, body) => {
    requests.push(body);
    return { ok: true, elapsed_ms: 0, remaining_ms: 10000 };
  });
  context.activeTab = "mapping";
  vm.runInContext(`
    mappingDraft.digits[0].a = [{start:30,end:32}, {start:34,end:33}];
  `, context);
  const pixels = [
    [0, 0, 30], [0, 0, 31], [0, 0, 32], [0, 1, 33], [0, 1, 34], [1, 0, 1]
  ].map(([group, range, index]) => {
    const pixel = { dataset: { group, range, index }, lit: false };
    pixel.classList = { toggle: (_name, lit) => { pixel.lit = lit; } };
    return pixel;
  });
  context.$("mappingSvg").querySelectorAll = () => pixels;
  const lit = () => pixels.filter(p => p.lit).map(p => p.dataset.index);
  context.$("mappingScope").value = "solid";
  context.paintMappingDot();
  assert.deepEqual(lit(), [30, 31, 32]);
  assert.equal(requests.length, 0);
  await context.enterMappingMode();
  assert.equal(requests[0].range, 0);
  assert.equal(requests[0].mode, "solid");
  assert.deepEqual(lit(), [30, 31, 32]);
  assert.equal(context.$("mappingTestStatus").textContent, "All Pixels · Device on");
  context.clock = 600;
  context.paintMappingDot();
  assert.deepEqual(lit(), [30, 31, 32]);
  vm.runInContext("mappingRange = 1; mappingRevision++", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).range, 1);
  assert.equal(requests.at(-1).mode, "solid");
  assert.deepEqual(lit(), [33, 34]);
  context.$("mappingScope").value = "range";
  vm.runInContext("mappingRevision++", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).range, 1);
  assert.equal(requests.at(-1).mode, "dot");
  assert.deepEqual(lit(), [34]);
  context.$("mappingScope").value = "group";
  vm.runInContext("mappingRevision++", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).range, null);
  assert.equal(requests.at(-1).mode, "dot");
  assert.deepEqual(lit(), [30, 34]);
  await context.exitMappingMode();
  assert.deepEqual(lit(), [32, 34]);
});

test("moving preview runs without Device mode, offline, and after Device test failure or expiry", async () => {
  const context = modeEditor(async () => { throw Error("Device unavailable"); });
  context.activeTab = "mapping";
  vm.runInContext("mappingDraft.digits[0].a = [{start:30,end:32}]", context);
  const pixels = [30, 31, 32].map(index => {
    const pixel = { dataset: { group: 0, range: 0, index }, lit: false };
    pixel.classList = { toggle: (_name, lit) => { pixel.lit = lit; } };
    return pixel;
  });
  context.$("mappingSvg").querySelectorAll = () => pixels;
  const lit = () => pixels.filter(p => p.lit).map(p => p.dataset.index);
  context.animateMappingDot();
  assert.deepEqual(lit(), [30]);
  assert.notEqual(vm.runInContext("mappingPreviewRaf", context), null);
  context.clock = 300;
  context.paintMappingDot();
  assert.deepEqual(lit(), [31]);
  context.offlineError = "offline";
  context.clock = 600;
  context.paintMappingDot();
  assert.deepEqual(lit(), [32]);
  context.offlineError = null;
  await assert.rejects(context.enterMappingMode(), /Device unavailable/);
  context.clock = 1200;
  context.paintMappingDot();
  assert.deepEqual(lit(), [31]);
  vm.runInContext("mappingTesting = true; mappingDeadline = 1000", context);
  context.clock = 1500;
  context.paintMappingDot();
  assert.deepEqual(lit(), [32]);
  context.document.hidden = true;
  context.paintMappingDot();
  assert.deepEqual(lit(), []);
  context.document.hidden = false;
  context.paintMappingDot();
  assert.deepEqual(lit(), [32]);
});

test("Mapping requires explicit entry, persists across tabs, and stops output when hidden or invalid", async () => {
  const requests = [];
  const context = modeEditor(async (_path, _method, body) => {
    requests.push(body);
    return { ok: true, elapsed_ms: context.clock, remaining_ms: body.action === "stop" ? 0 : 10000 };
  });
  context.updateMappingTest();
  assert.equal(requests.length, 0);
  context.activeTab = "mapping";
  context.updateMappingTest();
  assert.equal(requests.length, 0);
  await context.enterMappingMode();
  await flushRequests();
  assert.equal(requests.at(-1).action, "start");
  assert.equal(requests.at(-1).mode, "dot");
  context.clock = 3000;
  context.activeTab = "system";
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).action, "renew");
  assert.equal(vm.runInContext("mappingPhaseStart", context), 0);
  context.document.hidden = true;
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).action, "stop");
  const stopped = requests.length;
  context.clock = 14000;
  context.updateMappingTest();
  assert.equal(requests.length, stopped);
  context.document.hidden = false;
  vm.runInContext("mappingDraft.digits[0].a = []", context);
  context.updateMappingTest();
  assert.equal(requests.length, stopped);
  vm.runInContext("mappingDraft = mappingValue(config.strip)", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).action, "start");
  vm.runInContext("mappingDraft.digits[0].a = []", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(requests.at(-1).action, "stop");
});

test("hiding during a pending start queues a stop instead of leaving the test renewed", async () => {
  const requests = [];
  let finishStart;
  const context = modeEditor(async (_path, _method, body) => {
    requests.push(body.action);
    if (body.action === "start") return new Promise(resolve => { finishStart = resolve; });
    return { ok: true, elapsed_ms: 0, remaining_ms: 0 };
  });
  context.activeTab = "mapping";
  const entering = context.enterMappingMode();
  context.document.hidden = true;
  const stopped = context.stopMappingTest();
  finishStart({ ok: true, elapsed_ms: 0, remaining_ms: 10000 });
  await entering;
  await stopped;
  await flushRequests();
  assert.equal(requests[0], "start");
  assert.deepEqual(requests, ["start", "stop"]);
  assert.equal(vm.runInContext("mappingTesting", context), false);
  context.clock = 4000;
  context.updateMappingTest();
  assert.ok(!requests.includes("renew"));
});

test("invalid timing responses reject Device test state and back off instead of renewing", async () => {
  let requests = 0;
  const context = modeEditor(async () => {
    requests++;
    return { ok: true, elapsed_ms: 0, remaining_ms: 10001 };
  });
  context.activeTab = "mapping";
  vm.runInContext("mappingModeEnabled = true", context);
  context.updateMappingTest();
  await flushRequests();
  assert.equal(vm.runInContext("mappingTesting", context), false);
  context.clock = 1000;
  context.updateMappingTest();
  assert.equal(requests, 1);
});

test("saving while mode entry is pending queues exit before saving", async () => {
  const requests = [];
  let finishStart;
  const context = modeEditor(async (path, _method, body) => {
    if (path === "/api/mapping") {
      requests.push("save");
      return { ok: true };
    }
    requests.push(body.action);
    if (body.action === "start") return new Promise(resolve => { finishStart = resolve; });
    return { ok: true, elapsed_ms: 0, remaining_ms: 0 };
  });
  context.activeTab = "mapping";
  context.confirmModal = async () => true;
  context.refresh = async () => {};
  context.setActiveTab = name => { context.activeTab = name; };
  const entering = context.enterMappingMode();
  vm.runInContext("mappingBusy = true; mappingDraft.digits[0].a[0] = {start:31,end:30}", context);
  const save = context.saveMapping();
  await flushRequests();
  finishStart({ ok: true, elapsed_ms: 0, remaining_ms: 10000 });
  await entering;
  await save;
  assert.deepEqual(requests, ["start", "resume", "save"]);
  assert.equal(context.activeTab, "control");
});

test("exit restores the clock without navigation, preserves drafts, and never restarts a test", async () => {
  const requests = [];
  const context = modeEditor(async (_path, _method, body) => {
    requests.push(body.action);
    return { ok: true, elapsed_ms: 0, remaining_ms: body.action === "start" ? 10000 : 0 };
  });
  context.activeTab = "mapping";
  await context.enterMappingMode();
  vm.runInContext("mappingDraft.digits[0].a[0] = {start:31,end:30}", context);
  context.activeTab = "schedule";
  await context.exitMappingMode();
  assert.equal(context.activeTab, "schedule");
  assert.equal(context.mappingDirty(), true);
  context.clock = 20000;
  context.activeTab = "mapping";
  context.updateMappingTest();
  assert.deepEqual(requests, ["start", "resume"]);
  assert.equal(vm.runInContext("mappingModeEnabled", context), false);
});

test("OTA preparation stops renewals without requiring a resume request", async () => {
  const requests = [];
  const context = modeEditor(async (_path, _method, body) => {
    requests.push(body.action);
    return { ok: true, elapsed_ms: 0, remaining_ms: 10000 };
  });
  context.activeTab = "mapping";
  await context.enterMappingMode();
  context.prepareMappingOta();
  context.activeTab = "system";
  context.clock = 5000;
  context.updateMappingTest();
  assert.deepEqual(requests, ["start"]);
  assert.equal(vm.runInContext("mappingModeEnabled", context), false);
});
