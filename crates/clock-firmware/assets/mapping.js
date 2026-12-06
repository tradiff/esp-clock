"use strict";

const MAPPING_NAMES = ["Top (A)", "Upper right (B)", "Lower right (C)", "Bottom (D)", "Lower left (E)", "Upper left (F)", "Middle (G)"];
let mappingBase = null;
let mappingDraft = null;
let mappingGroup = 0;
let mappingRange = 0;
let mappingBusy = false;
let mappingOwner = null;
let mappingTesting = false;
let mappingPaused = false;
let mappingModeEnabled = false;
let mappingDeadline = 0;
let mappingPhaseStart = 0;
let mappingRenewAt = 0;
let mappingRetryAt = 0;
let mappingRequest = null;
let mappingRevision = 0;
let mappingRunningRevision = -1;
let mappingPreviewStart = 0;
let mappingPreviewRaf = null;
let mappingPaintKey = null;

function mappingGroups(mapping) {
  return mapping.digits.flatMap(d => PIXEL_SEGMENTS.map(s => d[s])).concat(mapping.colon);
}

function mappingValue(strip) {
  return JSON.parse(JSON.stringify({ digits: strip.digits, colon: strip.colon }));
}

function mappingDirty() {
  if (mappingDraft === null) return false;
  return JSON.stringify(mappingDraft) !== JSON.stringify({
    digits: mappingBase.digits,
    colon: mappingBase.colon
  });
}

function mappingProblem(mapping, pixelCount) {
  const occupied = new Map();
  for (const [group, ranges] of mappingGroups(mapping).entries()) {
    const label = group >= 28 ? `${group === 28 ? "Upper" : "Lower"} colon` : `Digit ${Math.floor(group / 7) + 1}, segment ${PIXEL_SEGMENTS[group % 7].toUpperCase()}`;
    if ((!ranges.length && group < 28) || ranges.length > 32) return { message: `${label} needs 1–32 ranges.`, group, range: 0, field: "start" };
    for (const [index, range] of ranges.entries()) {
      if (!Number.isInteger(range.start) || !Number.isInteger(range.end) ||
          range.start < 0 || range.start >= pixelCount || range.end < 0 || range.end >= pixelCount) {
        const field = !Number.isInteger(range.start) || range.start < 0 || range.start >= pixelCount ? "start" : "end";
        return { message: `${label}, range ${index + 1}: use whole-number indexes 0–${pixelCount - 1}.`, group, range: index, field };
      }
      for (let i = Math.min(range.start, range.end); i <= Math.max(range.start, range.end); i++) {
        if (occupied.has(i)) return { message: `${label}, range ${index + 1}: Pixel ${i} is already assigned. Choose an unused range.`, group, range: index, field: "start" };
        occupied.set(i, group);
      }
    }
  }
  return mapping.colon.every(ranges => !ranges.length)
    ? { message: "Colon needs at least one range.", group: 28, range: 0, field: "start" } : null;
}

function mappingConflict() {
  return !config || JSON.stringify(config.strip) !== JSON.stringify(mappingBase);
}

function mappingLocked() {
  return !config || Boolean(offlineError || lastStatus?.firmware?.pending_verify ||
    lastStatus?.firmware?.ota_state_known === false || lastStatus?.display?.driver_error || lastStatus?.display?.error);
}

function syncMapping() {
  if (!$("mappingEditor")) return;
  $("mappingUnavailable").hidden = Boolean(config);
  $("mappingEditor").disabled = !config || mappingBusy;
  if (typeof lastStatus?.mapping_test?.paused === "boolean" && !offlineError) {
    mappingPaused = lastStatus.mapping_test.paused;
  }
  if (!config) {
    updateMappingModeControl();
    return;
  }
  if (!mappingDraft || (!mappingDirty() && mappingConflict())) {
    mappingBase = JSON.parse(JSON.stringify(config.strip));
    mappingDraft = mappingValue(config.strip);
    mappingRange = 0;
    renderMapping();
  }
  updateMappingControls();
}

function updateMappingModeControl() {
  const active = mappingPaused || mappingModeEnabled || mappingTesting;
  const button = $("mappingModeToggle");
  button.textContent = active ? "Exit mapping mode" : "Enter mapping mode";
  button.className = active ? "btn-secondary" : "btn-primary";
  button.setAttribute("aria-pressed", String(active));
  button.setAttribute("aria-busy", String(mappingBusy));
  const problem = !mappingDraft || mappingConflict() || mappingProblem(mappingDraft, mappingBase.pixel_count) ||
    !mappingGroups(mappingDraft)[mappingGroup].length;
  button.disabled = mappingBusy || Boolean(offlineError) || (!active && (mappingLocked() || Boolean(problem)));
  const badge = $("mappingModeState");
  badge.textContent = active ? "Clock paused" : "Clock running";
  badge.className = active ? "pill pill-warn" : "pill pill-neutral";
  $("mappingModeHelp").textContent = active
    ? "Exit restores the clock · draft kept"
    : "Draft only · Device unchanged";
  updateMappingTestStatus();
}

function updateMappingTestStatus() {
  const outputActive = mappingTesting && Date.now() < mappingDeadline && !offlineError;
  const mode = mappingTestSelection().mode === "solid" ? "All Pixels" : "Moving dot";
  $("mappingTestStatus").textContent = `${mode} · ${offlineError ? "Device offline" : outputActive ? "Device on" : "preview only"}`;
}

function updateMappingControls() {
  if (!mappingDraft) return;
  const conflict = mappingConflict();
  const problem = conflict ? { message: "Mapping changed on Device. Discard edits to reload." } :
    mappingProblem(mappingDraft, mappingBase.pixel_count);
  $("mappingErrorText").textContent = problem?.message || "";
  $("mappingError").hidden = !problem;
  $("mappingErrorGo").hidden = !problem || conflict;
  $("mappingErrorGo").onclick = () => mappingAction(async () => {
    await changeMappingSelection(problem.group, problem.range);
  }).then(() => {
    const input = $("mappingRanges").querySelector(`[data-range="${problem.range}"][data-field="${problem.field}"]`);
    const target = input || $("mappingAdd");
    target.focus();
    target.scrollIntoView({ block: "center", behavior: "instant" });
  });
  for (const input of $("mappingRanges").querySelectorAll('input[type="number"]')) {
    const invalid = problem?.group === mappingGroup && problem.range === Number(input.dataset.range) && problem.field === input.dataset.field;
    input.setAttribute("aria-invalid", String(invalid));
    if (invalid) input.setAttribute("aria-describedby", "mappingErrorText");
    else input.removeAttribute("aria-describedby");
  }
  $("mappingDraftStatus").textContent = mappingDirty() ? "Unsaved changes" : "No changes";
  $("mappingSave").disabled = mappingBusy || mappingLocked() || !mappingDirty() || Boolean(problem);
  $("mappingDiscard").disabled = mappingBusy || (!mappingDirty() && !conflict);
  $("mappingAdd").disabled = mappingBusy || mappingGroups(mappingDraft)[mappingGroup].length >= 32;
  updateMappingModeControl();
  updateMappingTest();
}

function renderMapping() {
  if (!mappingDraft) return;
  const colon = mappingGroup >= 28;
  const dotName = mappingGroup === 28 ? "Upper dot" : "Lower dot";
  const label = colon ? `Colon · ${dotName}` : `Digit ${Math.floor(mappingGroup / 7) + 1} · ${MAPPING_NAMES[mappingGroup % 7]}`;
  $("mappingSelection").textContent = label;
  $("mappingTitle").textContent = colon ? `${dotName} ranges` : MAPPING_NAMES[mappingGroup % 7];
  $("mappingHardware").textContent = `${mappingBase.pixel_count} Pixels · GPIO ${mappingBase.data_pin}`;
  $("mappingBounds").textContent = `Indexes 0–${mappingBase.pixel_count - 1}`;
  $("mappingDigit").value = colon ? "4" : String(Math.floor(mappingGroup / 7));
  const select = $("mappingSegment");
  select.replaceChildren();
  for (const [i, name] of (colon ? ["Upper dot", "Lower dot"] : MAPPING_NAMES).entries()) select.add(new Option(name, i));
  select.value = colon ? String(mappingGroup - 28) : String(mappingGroup % 7);
  $("mappingScope").querySelector('option[value="group"]').textContent = colon ? "Whole dot" : "Whole segment";
  renderMappingRanges();
  drawMapping();
  updateMappingControls();
}

function mappingRangeButton(label, iconPath) {
  const button = makeEl("button", "btn-ghost mapping-range-button");
  button.type = "button";
  button.setAttribute("aria-label", label);
  button.title = label;
  const icon = document.createElementNS(SVG_NS, "svg");
  icon.setAttribute("viewBox", "0 0 20 20");
  icon.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", iconPath);
  icon.append(path);
  button.append(icon);
  return button;
}

function moveMappingRange(index, offset) {
  const ranges = mappingGroups(mappingDraft)[mappingGroup];
  const destination = index + offset;
  if (index < 0 || index >= ranges.length || destination < 0 || destination >= ranges.length) return;
  const selected = ranges[mappingRange];
  const [range] = ranges.splice(index, 1);
  ranges.splice(destination, 0, range);
  mappingRange = ranges.indexOf(selected);
  renderMapping();
}

function renderMappingRanges() {
  const container = $("mappingRanges");
  container.replaceChildren();
  const ranges = mappingGroups(mappingDraft)[mappingGroup];
  let count = 0;
  ranges.forEach((range, index) => {
    count += Number.isInteger(range.end - range.start) ? Math.abs(range.end - range.start) + 1 : 0;
    const row = makeEl("div", `mapping-range${index === mappingRange ? " selected" : ""}`);
    const radio = makeEl("input");
    radio.type = "radio";
    radio.name = "mappingRange";
    radio.dataset.range = index;
    radio.dataset.field = "select";
    radio.checked = index === mappingRange;
    radio.setAttribute("aria-label", `Select range ${index + 1}`);
    radio.onchange = () => mappingAction(() => changeMappingSelection(mappingGroup, index));
    const pick = makeEl("label", "mapping-range-pick");
    pick.append(radio);
    row.append(pick);
    for (const key of ["start", "end"]) {
      const input = makeEl("input");
      input.type = "number";
      input.min = "0";
      input.max = String(mappingBase.pixel_count - 1);
      input.step = "1";
      input.value = range[key] ?? "";
      input.dataset.range = index;
      input.dataset.field = key;
      input.setAttribute("aria-label", `${key === "start" ? "First" : "Last"} Pixel of range ${index + 1}`);
      input.oninput = () => {
        range[key] = input.value === "" ? null : Number(input.value);
        drawMapping();
        updateMappingControls();
        $("mappingCount").textContent = `${ranges.length} ranges`;
      };
      row.append(input);
    }
    const direction = mappingRangeButton(`Reverse range ${index + 1}`, "M4 6h12m-4-4 4 4-4 4M16 14H4m4-4-4 4 4 4");
    direction.dataset.range = index;
    direction.dataset.field = "direction";
    direction.onclick = () => mappingAction(async () => {
      [range.start, range.end] = [range.end, range.start];
      renderMapping();
    });
    const actions = makeEl("div", "mapping-range-actions");
    actions.append(direction);
    for (const [offset, label, path] of [
      [-1, "up", "M10 16V4m-5 5 5-5 5 5"],
      [1, "down", "M10 4v12m-5-5 5 5 5-5"]
    ]) {
      const move = mappingRangeButton(`Move range ${index + 1} ${label}`, path);
      move.disabled = index + offset < 0 || index + offset >= ranges.length;
      move.onclick = () => mappingAction(() => moveMappingRange(index, offset)).then(() => {
        $("mappingRanges").querySelectorAll('input[type="radio"]')[index + offset]?.focus();
      });
      actions.append(move);
    }
    const remove = mappingRangeButton(`Remove range ${index + 1}`, "M4 5h12M8 5V3h4v2M6 5l1 12h6l1-12M9 8v6m2-6v6");
    remove.classList.add("mapping-remove");
    remove.onclick = () => mappingAction(async () => {
      ranges.splice(index, 1);
      mappingRange = Math.max(0, Math.min(mappingRange, ranges.length - 1));
      renderMapping();
    });
    actions.append(remove);
    row.append(actions);
    container.append(row);
  });
  if (!ranges.length) container.append(makeEl("p", "prose", "No ranges assigned. Add a range to map this segment."));
  $("mappingCount").textContent = mappingProblem(mappingDraft, mappingBase.pixel_count)
    ? `${ranges.length} ranges` : `${ranges.length} ranges · ${count} Pixels`;
}

function drawMapping() {
  mappingRevision++;
  mappingPreviewStart = Date.now();
  mappingPaintKey = null;
  const svg = $("mappingSvg");
  svg.replaceChildren();
  const pixels = displayPixels({ ...mappingBase, ...mappingDraft });
  for (let group = 0; group < 30; group++) {
    const colon = group >= 28;
    const g = document.createElementNS(SVG_NS, "g");
    g.setAttribute("class", `mapping-segment${group === mappingGroup ? " selected" : ""}`);
    g.setAttribute("role", "button");
    g.setAttribute("tabindex", "-1");
    g.setAttribute("aria-pressed", String(group === mappingGroup));
    g.setAttribute("aria-label", colon ? `${group === 28 ? "Upper" : "Lower"} colon dot` : `Digit ${Math.floor(group / 7) + 1}, ${MAPPING_NAMES[group % 7]}`);
    const [x1, y1, x2, y2] = colon ? [111, PIXEL_COLON_YS[group - 28] - 5, 111, PIXEL_COLON_YS[group - 28] + 5] : PIXEL_ENDPOINTS[group % 7];
    const dx = colon ? 16 : PIXEL_DIGIT_XS[Math.floor(group / 7)] + 16;
    const hit = document.createElementNS(SVG_NS, "rect");
    for (const [attr, value] of Object.entries({
      x: dx + x1 - 6, y: y1, width: x2 - x1 + 12,
      height: y2 - y1 + 8, fill: "transparent"
    })) hit.setAttribute(attr, String(value));
    g.append(hit);
    for (const pixel of pixels.filter(p => p.group === group)) {
      const active = group === mappingGroup && ($("mappingScope").value === "group" || pixel.range === mappingRange);
      g.append(createDisplayPixel(pixel, `mapping-pixel${active ? " active" : ""}${pixel.index === null ? " empty" : ""}`));
    }
    g.onclick = () => {
      if (!$("mappingEditor").disabled) mappingAction(() => changeMappingSelection(group));
    };
    g.onkeydown = event => {
      if (event.key === "Enter" || event.key === " ") { event.preventDefault(); g.onclick(); }
    };
    svg.append(g);
  }
  PIXEL_DIGIT_XS.forEach((dx, index) => {
    const label = document.createElementNS(SVG_NS, "text");
    label.setAttribute("x", String(dx + 34));
    label.setAttribute("y", "79");
    label.setAttribute("text-anchor", "middle");
    label.textContent = `Digit ${index + 1}`;
    svg.append(label);
  });
  paintMappingDot();
  if (mappingPreviewRaf === null) animateMappingDot();
}

async function changeMappingSelection(group, range = 0) {
  mappingGroup = group;
  mappingRange = range;
  renderMapping();
}

async function addMappingRange() {
  const used = new Set();
  for (const range of mappingGroups(mappingDraft).flat()) {
    if (Number.isInteger(range.start) && Number.isInteger(range.end)) {
      for (let i = Math.max(0, Math.min(range.start, range.end)); i <= Math.min(mappingBase.pixel_count - 1, Math.max(range.start, range.end)); i++) used.add(i);
    }
  }
  let start = 0;
  while (used.has(start) && start < mappingBase.pixel_count) start++;
  if (start >= mappingBase.pixel_count) throw Error("All Pixels are assigned. Edit or remove an existing range first.");
  const ranges = mappingGroups(mappingDraft)[mappingGroup];
  ranges.push({ start, end: start });
  mappingRange = ranges.length - 1;
  renderMapping();
}

function mappingUpdate() {
  if (mappingConflict()) throw Error("The saved mapping changed. Discard your draft to load the latest mapping.");
  const problem = mappingProblem(mappingDraft, mappingBase.pixel_count);
  if (problem) throw Error(problem.message);
  return { expected_strip: mappingBase, mapping: mappingDraft };
}

function testOwner() {
  if (!mappingOwner) {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    mappingOwner = Array.from(bytes, n => n.toString(16).padStart(2, "0")).join("");
  }
  return mappingOwner;
}

function clearMappingTest() {
  mappingTesting = false;
  mappingPaintKey = null;
  paintMappingDot();
}

function mappingDotIndex(range, elapsedMs) {
  const offset = Math.floor(Math.max(0, elapsedMs) / 300) % (Math.abs(range.end - range.start) + 1);
  return range.start > range.end ? range.start - offset : range.start + offset;
}

function mappingTestSelection() {
  const value = $("mappingScope").value;
  return { range: value === "group" ? null : mappingRange, mode: value === "solid" ? "solid" : "dot" };
}

function paintMappingDot() {
  if (!$("mappingSvg")) return;
  const now = Date.now();
  const running = mappingDraft && activeTab === "mapping" && !document.hidden;
  const mode = mappingTestSelection().mode;
  const phaseStart = mappingTesting && mappingRunningRevision === mappingRevision && now < mappingDeadline && !offlineError
    ? mappingPhaseStart : mappingPreviewStart;
  const step = running ? (mode === "solid" ? "solid" : Math.floor(Math.max(0, now - phaseStart) / 300)) : "off";
  const key = `${mappingRevision}:${step}`;
  if (key === mappingPaintKey) return;
  mappingPaintKey = key;
  $("mappingSvg").classList.toggle("testing", running);
  const ranges = mappingDraft ? mappingGroups(mappingDraft)[mappingGroup] : [];
  for (const pixel of $("mappingSvg").querySelectorAll(".mapping-pixel")) {
    const lane = Number(pixel.dataset.range);
    const range = ranges[lane];
    const selected = $("mappingScope").value === "group" || lane === mappingRange;
    const valid = range && Number.isInteger(range.start) && Number.isInteger(range.end) &&
      range.start >= 0 && range.start < mappingBase.pixel_count && range.end >= 0 && range.end < mappingBase.pixel_count;
    const lit = running && Number(pixel.dataset.group) === mappingGroup && selected && valid && pixel.dataset.index !== "" &&
      (mode === "solid"
        ? Number(pixel.dataset.index) >= Math.min(range.start, range.end) && Number(pixel.dataset.index) <= Math.max(range.start, range.end)
        : Number(pixel.dataset.index) === mappingDotIndex(range, now - phaseStart));
    pixel.classList.toggle("test-lit", Boolean(lit));
  }
}

function animateMappingDot() {
  mappingPreviewRaf = null;
  paintMappingDot();
  if (mappingDraft && activeTab === "mapping" && !document.hidden) {
    mappingPreviewRaf = requestAnimationFrame(animateMappingDot);
  }
}

async function sendMappingTest(command, revision = -1) {
  const previous = mappingRequest;
  const request = (async () => {
    if (previous) await previous.catch(() => {});
    const sent = Date.now();
    const value = await api("/api/mapping-test", "POST", { ...command, owner: testOwner() });
    if (value.ok !== true || !Number.isSafeInteger(value.elapsed_ms) || value.elapsed_ms < 0 ||
        !Number.isSafeInteger(value.remaining_ms) || value.remaining_ms < 0 || value.remaining_ms > 10000) {
      throw Error("Invalid mapping test timing response");
    }
    const now = Date.now();
    clearMappingTest();
    mappingPaused = command.action !== "resume";
    if (lastStatus) lastStatus.mapping_test = { paused: mappingPaused, remaining_ms: value.remaining_ms };
    if (command.action === "start" || command.action === "renew") {
      mappingTesting = true;
      mappingPhaseStart = now - value.elapsed_ms - (now - sent) / 2;
      mappingDeadline = now + value.remaining_ms - (now - sent) / 2;
      mappingRenewAt = now + 3000;
      if (command.action === "start") {
        mappingRunningRevision = revision;
      }
      mappingPaintKey = null;
      paintMappingDot();
      if (mappingPreviewRaf === null) animateMappingDot();
    }
    updateMappingTestStatus();
    return value;
  })();
  mappingRequest = request;
  try { return await request; }
  finally { if (mappingRequest === request) mappingRequest = null; }
}

async function stopMappingTest() {
  if (!mappingTesting && !mappingRequest) return;
  clearMappingTest();
  await sendMappingTest({ action: "stop" });
}

function mappingShouldTest() {
  return mappingModeEnabled && !document.hidden && mappingDraft &&
    mappingGroups(mappingDraft)[mappingGroup].length > 0 &&
    !mappingLocked() && !mappingConflict() && !mappingProblem(mappingDraft, mappingBase.pixel_count);
}

function updateMappingTest() {
  if (!$("mappingSvg") || mappingBusy || mappingRequest || Date.now() < mappingRetryAt) return;
  let command = null;
  if (!mappingShouldTest()) {
    if (mappingTesting) command = { action: "stop" };
  } else if (!mappingTesting || mappingRunningRevision !== mappingRevision || Date.now() >= mappingDeadline) {
    command = {
      action: "start", update: mappingUpdate(), group: mappingGroup,
      ...mappingTestSelection()
    };
  } else if (Date.now() >= mappingRenewAt) {
    command = { action: "renew" };
  }
  if (!command) return;
  sendMappingTest(command, mappingRevision).then(async () => {
    if (mappingTesting && !mappingRequest && !mappingShouldTest()) await stopMappingTest();
    updateMappingTestStatus();
  }).catch(error => {
    clearMappingTest();
    mappingRetryAt = Date.now() + 5000;
    updateMappingTestStatus();
    notice(error.message, "error");
  });
}

async function enterMappingMode() {
  const update = mappingUpdate();
  mappingModeEnabled = true;
  mappingRetryAt = 0;
  try {
    await sendMappingTest({
      action: "start", update, group: mappingGroup,
      ...mappingTestSelection()
    }, mappingRevision);
    await refresh();
  } catch (error) {
    mappingModeEnabled = false;
    throw error;
  }
}

async function exitMappingMode() {
  mappingModeEnabled = false;
  mappingRetryAt = 0;
  clearMappingTest();
  await sendMappingTest({ action: "resume" });
  await refresh();
}

function prepareMappingOta() {
  mappingModeEnabled = false;
  clearMappingTest();
}

async function saveMapping() {
  const update = mappingUpdate();
  const ok = await confirmModal({
    title: "Save Pixel mapping?",
    message: "Saves these ranges, exits mapping mode, and restores the default Preset or Schedule. Any live override is reset. Calibration and all other settings are unchanged.",
    okLabel: "Save mapping"
  });
  if (!ok) return;
  if (mappingPaused || mappingModeEnabled || mappingTesting || mappingRequest) await exitMappingMode();
  await api("/api/mapping", "PUT", update);
  mappingBase = null;
  mappingDraft = null;
  setActiveTab("control");
  await refresh(true);
  notice("Pixel mapping saved", "ok");
}

async function mappingAction(fn) {
  if (mappingBusy) return;
  const focused = document.activeElement;
  const rangeFocus = focused?.closest?.("#mappingRanges")
    ? { range: focused.dataset.range, field: focused.dataset.field } : null;
  const segmentFocus = focused?.closest?.(".mapping-segment")?.getAttribute("aria-label");
  mappingBusy = true;
  $("mappingEditor").disabled = true;
  updateMappingModeControl();
  renderBanners(lastStatus);
  try { await fn(); } catch (error) { notice(error.message, "error"); }
  finally {
    mappingBusy = false;
    syncMapping();
    renderBanners(lastStatus);
    if (focused?.isConnected && !focused.disabled) focused.focus({ preventScroll: true });
    else if (rangeFocus) $("mappingRanges").querySelector(`[data-range="${rangeFocus.range}"][data-field="${rangeFocus.field}"]`)?.focus({ preventScroll: true });
    else if (segmentFocus) $("mappingSvg").querySelector(`[aria-label="${segmentFocus}"]`)?.focus({ preventScroll: true });
  }
}

if ($("mappingDigit")) {
  $("mappingDigit").onchange = () => mappingAction(() => changeMappingSelection(
    $("mappingDigit").value === "4" ? 28 : Number($("mappingDigit").value) * 7 + (mappingGroup >= 28 ? 0 : mappingGroup % 7)
  ));
  $("mappingSegment").onchange = () => mappingAction(() => changeMappingSelection(
    Math.floor(mappingGroup / 7) * 7 + Number($("mappingSegment").value)
  ));
  $("mappingAdd").onclick = () => mappingAction(addMappingRange);
  $("mappingScope").onchange = () => mappingAction(async () => { drawMapping(); });
  $("mappingModeToggle").onclick = () => mappingAction(
    mappingPaused || mappingModeEnabled || mappingTesting || mappingRequest ? exitMappingMode : enterMappingMode
  );
  $("mappingSave").onclick = () => mappingAction(saveMapping);
  $("mappingDiscard").onclick = () => mappingAction(async () => {
    if (mappingDirty() && !await confirmModal({
      title: "Discard mapping edits?",
      message: "All unsaved ranges and directions will be lost.",
      okLabel: "Discard edits",
      danger: true
    })) return;
    await stopMappingTest();
    await refresh(true);
    mappingBase = null;
    mappingDraft = null;
    syncMapping();
  });
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) stopMappingTest().catch(() => {});
    else {
      if (mappingPreviewRaf === null) animateMappingDot();
      updateMappingTest();
    }
  });
  window.addEventListener("beforeunload", event => {
    if (mappingDirty()) { event.preventDefault(); event.returnValue = ""; }
  });
  window.addEventListener("pagehide", () => {
    if (mappingTesting) fetch("/api/mapping-test", {
      method: "POST", headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ action: "stop", owner: testOwner() }), keepalive: true
    }).catch(() => {});
  });
  setInterval(updateMappingTest, 250);
  syncMapping();
}
