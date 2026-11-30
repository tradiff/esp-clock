"use strict";

const $ = id => document.getElementById(id);
const SVG_NS = "http://www.w3.org/2000/svg";

// Seven-segment bitmasks matching crates/clock-core/src/render.rs (a..g = bits 0..6)
const DIGIT_MASKS = [0x3f, 0x06, 0x5b, 0x4f, 0x66, 0x6d, 0x7d, 0x07, 0x7f, 0x6f];
const SEG_RECTS = [
  [5, 2, 26, 5],   // a
  [31, 7, 5, 26],  // b
  [31, 39, 5, 26], // c
  [5, 65, 26, 5],  // d
  [0, 39, 5, 26],  // e
  [0, 7, 5, 26],   // f
  [5, 33, 26, 5]   // g
];
const DIGIT_XS = [16, 66, 152, 202];

let config = null;
let lastStatus = null;
let lastConfigEpoch = null;
let refreshing = null;
let toastTimer = null;
let offlineError = null;
let rebootWatch = false;
let activeTab = "control";
let editingRuleMinute = null;

// Coalescing immediate live-control state
let liveDebounceTimer = null;
let liveInFlight = false;
let liveQueuedPayload = null;
let liveDirtyUntil = 0;

function setAttr(el, name, value) {
  if (!el) return;
  if (typeof el.setAttribute === "function") el.setAttribute(name, value);
  else el[name] = value;
}

function setHidden(el, hidden) {
  if (el) el.hidden = hidden;
}

function appendTo(parent, ...nodes) {
  if (!parent) return;
  if (typeof parent.append === "function") {
    parent.append(...nodes);
  } else {
    parent.children = parent.children || [];
    for (const node of nodes) {
      if (node !== null && node !== undefined) parent.children.push(node);
    }
    const text = nodes
      .map(n => (typeof n === "string" ? n : n?.textContent || ""))
      .join("");
    if (text) parent.textContent = `${parent.textContent || ""}${text}`;
  }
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
    setAttr(target, "role", tone === "error" ? "alert" : "status");
    setAttr(target, "aria-live", tone === "error" ? "assertive" : "polite");
  }
  const toast = $("toast");
  if (toast) {
    if (toast.dataset) toast.dataset.tone = tone;
    else setAttr(toast, "data-tone", tone);
    toast.hidden = !text;
    if (toastTimer) clearTimeout(toastTimer);
    if (text && tone === "ok" && typeof setTimeout === "function") {
      toastTimer = setTimeout(() => { toast.hidden = true; }, 4000);
    }
  }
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

function animationText(animation) {
  return animation?.type === "solid" ? `Solid ${animation.color}` : "Startup";
}

function parseHexColor(raw) {
  const trimmed = String(raw || "").trim();
  const hex = trimmed.startsWith("#") ? trimmed : `#${trimmed}`;
  if (!/^#[0-9a-fA-F]{6}$/.test(hex)) throw Error("Enter a #RRGGBB Animation color");
  return hex.toUpperCase();
}

function syncColorInputs(pickerId, hexId, value) {
  const hex = parseHexColor(value);
  if ($(pickerId)) $(pickerId).value = hex.toLowerCase();
  if ($(hexId)) $(hexId).value = hex;
  if (pickerId === "color") updateSwatchSelection(hex);
  return hex;
}

function updateSwatchSelection(hex) {
  const normalized = String(hex || "").toUpperCase();
  for (const button of document.querySelectorAll?.(".swatch") || []) {
    const match = (button.dataset?.color || "").toUpperCase() === normalized;
    setAttr(button, "aria-pressed", match ? "true" : "false");
  }
}

function normalizedColor(pickerId, hexId, { sync = true } = {}) {
  const raw = $(hexId)?.value?.trim() ? $(hexId).value : $(pickerId).value;
  const value = parseHexColor(raw);
  const channels = [1, 3, 5].map(offset => parseInt(value.slice(offset, offset + 2), 16));
  const maximum = Math.max(...channels);
  if (!maximum) throw Error("Choose a nonblack Animation color");
  const normalized = `#${channels.map(channel => Math.round(channel * 255 / maximum).toString(16).padStart(2, "0")).join("")}`.toUpperCase();
  if (sync) syncColorInputs(pickerId, hexId, normalized);
  return normalized;
}

function currentLivePayload({ strict = false, syncColor = true } = {}) {
  const bEl = $("brightness");
  if (!bEl || bEl.value === "") {
    if (strict) throw Error("Enter a Brightness value");
    return null;
  }
  const min = Number(bEl.min || config?.minimum_brightness || 2);
  const max = Number(bEl.max || config?.calibrated_ceiling || 255);
  const raw = Number(bEl.value);
  if (Number.isNaN(raw)) {
    if (strict) throw Error("Enter a valid Brightness number");
    return null;
  }
  if (raw < min || raw > max) {
    if (strict) throw Error(`Brightness must be between ${min} and ${max} (calibrated ceiling)`);
    return null;
  }
  const color = normalizedColor("color", "colorHex", { sync: syncColor });
  return {
    action: "ad_hoc",
    brightness: raw,
    animation: { type: "solid", color }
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

function sendLiveNow({ strict = false, syncColor = true } = {}) {
  if (liveDebounceTimer) {
    clearTimeout(liveDebounceTimer);
    liveDebounceTimer = null;
  }
  let payload;
  try {
    payload = currentLivePayload({ strict, syncColor });
  } catch (error) {
    if (strict) notice(error.message, "error");
    return Promise.resolve(false);
  }
  if (!payload) return Promise.resolve(false);
  liveQueuedPayload = payload;
  renderClockPreview();
  return flushLiveQueue();
}

function scheduleLiveSend(delayMs = 90) {
  renderClockPreview();
  if (liveDebounceTimer) clearTimeout(liveDebounceTimer);
  if (delayMs <= 0 || typeof setTimeout !== "function") {
    return sendLiveNow({ strict: false, syncColor: true });
  }
  liveDebounceTimer = setTimeout(() => {
    liveDebounceTimer = null;
    sendLiveNow({ strict: false, syncColor: true });
  }, delayMs);
  return Promise.resolve();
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
  return Boolean(fw.pending_verify || fw.ota_state_known === false);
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
  for (const tab of document.querySelectorAll?.(".tab") || []) {
    const selected = tab.dataset?.tab === name;
    setAttr(tab, "aria-selected", selected ? "true" : "false");
  }
  const panels = { control: "panelControl", schedule: "panelSchedule", system: "panelSystem" };
  for (const [key, id] of Object.entries(panels)) {
    setHidden($(id), key !== name);
  }
}

function buildClockSvg() {
  const svg = $("clockSvg");
  if (!svg || typeof document.createElementNS !== "function") return;
  svg.replaceChildren();
  DIGIT_XS.forEach((dx, digitIdx) => {
    const g = document.createElementNS(SVG_NS, "g");
    g.setAttribute("transform", `translate(${dx}, 2)`);
    SEG_RECTS.forEach(([x, y, w, h], segIdx) => {
      const rect = document.createElementNS(SVG_NS, "rect");
      rect.setAttribute("x", String(x));
      rect.setAttribute("y", String(y));
      rect.setAttribute("width", String(w));
      rect.setAttribute("height", String(h));
      rect.setAttribute("rx", "2.5");
      rect.setAttribute("class", "seg");
      rect.setAttribute("data-digit", String(digitIdx));
      rect.setAttribute("data-seg", String(segIdx));
      g.appendChild(rect);
    });
    svg.appendChild(g);
  });
  [24, 50].forEach(cy => {
    const dot = document.createElementNS(SVG_NS, "rect");
    dot.setAttribute("x", "126");
    dot.setAttribute("y", String(cy));
    dot.setAttribute("width", "7");
    dot.setAttribute("height", "7");
    dot.setAttribute("rx", "2");
    dot.setAttribute("class", "seg");
    dot.setAttribute("data-colon", "1");
    svg.appendChild(dot);
  });
}

function renderClockPreview() {
  const svg = $("clockSvg");
  if (!svg || !lastStatus) return;

  const status = lastStatus;
  const configured = status.display?.configured !== false;
  const fault = anyFault(status);
  const local = status.local_time;
  const ceiling = config?.calibrated_ceiling || 255;

  let color = status.animation?.color || "#FF8000";
  let brightness = status.brightness ?? config?.startup_brightness ?? config?.minimum_brightness ?? 2;
  if (isLiveBusy()) {
    try { color = parseHexColor($("colorHex")?.value || $("color")?.value); } catch (_) {}
    const draftB = Number($("brightness")?.value);
    if (!Number.isNaN(draftB) && draftB > 0) brightness = draftB;
  }

  const ratio = Math.max(0, Math.min(1, brightness / Math.max(1, ceiling)));
  const visualOpacity = configured ? (0.16 + 0.84 * Math.sqrt(ratio)).toFixed(2) : "0";
  if (svg.style) {
    svg.style.setProperty("--seg-color", color);
    svg.style.setProperty("--seg-opacity", visualOpacity);
  }

  let digitMasks = [0x40, 0x40, 0x40, 0x40];
  let colonOn = fault;
  let ariaLabel = "Device Display mask showing four hyphens while awaiting trustworthy time";

  if (!configured) {
    digitMasks = [0, 0, 0, 0];
    colonOn = false;
    ariaLabel = "Device pixel output disabled";
  } else if (local && /^\d{2}:\d{2}$/.test(local)) {
    const [h24, m] = local.split(":").map(Number);
    const h12 = (h24 % 12) || 12;
    const d0 = Math.floor(h12 / 10);
    digitMasks = [
      d0 === 0 ? 0 : DIGIT_MASKS[d0],
      DIGIT_MASKS[h12 % 10],
      DIGIT_MASKS[Math.floor(m / 10)],
      DIGIT_MASKS[m % 10]
    ];
    colonOn = true;
    ariaLabel = `Device Display mask showing ${h12}:${String(m).padStart(2, "0")}${fault ? " with Fault color override on colon" : ""}`;
  }

  if (typeof svg.querySelectorAll === "function") {
    for (const seg of svg.querySelectorAll("[data-digit]")) {
      const d = Number(seg.getAttribute("data-digit"));
      const s = Number(seg.getAttribute("data-seg"));
      const on = (digitMasks[d] & (1 << s)) !== 0;
      seg.setAttribute("class", on ? "seg seg-on" : "seg");
    }
    for (const col of svg.querySelectorAll("[data-colon]")) {
      col.setAttribute("class", !colonOn ? "seg" : fault ? "seg seg-fault" : "seg seg-on");
    }
  }
  setAttr(svg, "aria-label", ariaLabel);
}

function makePill(text, tone = "neutral", dot = false) {
  const pill = makeEl("span", `pill pill-${tone}`);
  if (dot) appendTo(pill, makeEl("span", "pill-dot"));
  appendTo(pill, document.createTextNode ? document.createTextNode(text) : text);
  return pill;
}

function addMetric(parent, label, valueText, { swatch = null, sub = null } = {}) {
  const wrap = makeEl("div", "metric");
  const dt = makeEl("dt", "", label);
  const dd = makeEl("dd");
  if (swatch) {
    const chip = makeEl("span", "dot");
    if (chip.style) chip.style.setProperty("--swatch", swatch);
    appendTo(dd, chip);
  }
  appendTo(dd, makeEl("span", "", valueText));
  if (sub) appendTo(dd, makeEl("span", "metric-sub", sub));
  appendTo(wrap, dt, dd);
  appendTo(parent, wrap);
}

function addDetail(parent, label, valueText) {
  const wrap = makeEl("div");
  appendTo(wrap, makeEl("dt", "", label), makeEl("dd", "", valueText));
  appendTo(parent, wrap);
}

function renderBanners(status) {
  const box = $("banners");
  if (!box) return;
  box.replaceChildren();

  const addBanner = (tag, text, danger = false) => {
    const el = makeEl("div", danger ? "banner banner-danger" : "banner");
    setAttr(el, "role", danger ? "alert" : "status");
    appendTo(el, makeEl("span", "banner-tag", tag), makeEl("span", "", text));
    appendTo(box, el);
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
  if ($("deviceTitle")) $("deviceTitle").textContent = status.hostname || "Device administration";

  const pills = $("healthPills");
  if (pills) {
    pills.replaceChildren();
    const wifiText = status.wifi?.connected
      ? `WiFi ${status.wifi.rssi ?? "?"} dBm`
      : `WiFi down (${formatDuration(status.wifi?.disconnected_seconds)})`;
    appendTo(pills, makePill(wifiText, status.wifi?.connected ? "ok" : "danger", true));
    appendTo(pills, makePill(
      status.ntp_succeeded ? `NTP ${formatDuration(status.last_ntp_age_seconds)} ago` : "NTP pending",
      status.faults?.stale_ntp || !status.ntp_succeeded ? "warn" : "ok"
    ));
    if (status.schedule?.override) appendTo(pills, makePill("Schedule override", "warn"));
    if (anyFault(status)) appendTo(pills, makePill("Fault active", "warn", true));
  }

  const out = $("status");
  if (out) {
    out.replaceChildren();
    const active = status.brightness === null ? "Startup" : status.active_preset || "Ad-hoc";
    const brightnessText = status.brightness === null ? "Startup" : String(status.brightness);
    addMetric(out, "Active Preset", active, {
      sub: status.schedule?.override ? "Override active" : status.schedule?.rule_count ? "From Schedule" : null
    });
    addMetric(out, "Brightness", brightnessText);
    addMetric(out, "Animation", animationText(status.animation), {
      swatch: status.animation?.color || null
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
          ? `Confirmed · ceiling ${config.calibrated_ceiling} (min ${config.minimum_brightness})`
          : `Uncalibrated (ceiling ${config.calibrated_ceiling})`
      );
    }
  }

  const bootPill = $("telemetryBoot");
  if (bootPill) {
    const health = status.firmware?.boot_health || "unknown";
    bootPill.textContent = `Boot: ${health}`;
    bootPill.className = health === "healthy" ? "pill pill-ok" : "pill pill-warn";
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
      calBadge.textContent = `Calibrated · ceiling ${config.calibrated_ceiling}`;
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
  for (const id of ["openSavePreset", "savePreset", "putRule", "setDefault", "import"]) {
    if ($(id)) $(id).disabled = locked || (id === "openSavePreset" && !config);
  }

  renderBanners(status);
  renderClockPreview();
}

function presetReferences(name) {
  const refs = [];
  if (!config) return refs;
  const lower = name.toLowerCase();
  if (lastStatus?.active_preset && lastStatus.active_preset.toLowerCase() === lower) refs.push("active live");
  if (config.default_preset && config.default_preset.toLowerCase() === lower) refs.push("default Preset");
  if (config.schedule?.some(r => r.preset.toLowerCase() === lower)) refs.push("Schedule");
  return refs;
}

function confirmModal({ title, message, extra = "", okLabel = "Confirm", danger = true }) {
  const dialog = $("confirmDialog");
  if (!dialog || typeof dialog.showModal !== "function") {
    return Promise.resolve(true);
  }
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
    dialog.onclose = () => finish(dialog.returnValue === "confirm" || dialog.returnValue === "");
    okBtn.value = "confirm";
    dialog.showModal();
  });
}

function startScheduleEdit(rule) {
  editingRuleMinute = rule.start_minute;
  if ($("ruleTime")) $("ruleTime").value = formatMinute(rule.start_minute);
  if ($("rulePreset")) $("rulePreset").value = rule.preset;
  if ($("putRule")) $("putRule").textContent = "Save rule";
  setHidden($("cancelRuleEdit"), false);
  if ($("ruleTime") && typeof $("ruleTime").focus === "function") $("ruleTime").focus();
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
  if (dialog && typeof dialog.showModal === "function") {
    dialog.showModal();
    $("newName").focus();
    $("newName").select();
  }
}

async function saveCurrentToPreset(name, overwrite, trigger = null) {
  const trimmed = String(name || "").trim();
  if (!trimmed) {
    notice("Enter a Preset name", "error");
    return false;
  }
  const ok = await sendLiveNow({ strict: true, syncColor: true });
  if (!ok) return false;
  const saved = await action(
    () => api("/api/live", "POST", { action: "save_to_preset", name: trimmed, overwrite }),
    { trigger, successText: overwrite ? `Overwrote "${trimmed}"` : `Saved Preset "${trimmed}"` }
  );
  if (saved && $("savePresetDialog") && typeof $("savePresetDialog").close === "function") {
    $("savePresetDialog").close();
  }
  return saved;
}

function populateSavePresetList() {
  const list = $("savePresetList");
  const block = $("saveOverwriteBlock");
  if (!list) return;
  list.replaceChildren();
  const presets = config?.presets || [];
  setHidden(block, presets.length === 0);

  for (const preset of presets) {
    const row = makeEl("div", "item-row");
    const main = makeEl("div", "item-main");
    const chip = makeEl("span", "swatch-chip");
    if (chip.style && preset.animation?.color) chip.style.setProperty("--swatch", preset.animation.color);
    const info = makeEl("div", "item-info");
    appendTo(info, makeEl("div", "item-title", preset.name));
    appendTo(info, makeEl("div", "item-meta", `Brightness ${preset.brightness} · ${animationText(preset.animation)}`));
    appendTo(main, chip, info);

    const actions = makeEl("div", "item-actions");
    const overwriteBtn = makeEl("button", "btn-secondary btn-sm", "Overwrite");
    overwriteBtn.type = "button";
    overwriteBtn.onclick = () => saveCurrentToPreset(preset.name, true, overwriteBtn);
    appendTo(actions, overwriteBtn);

    appendTo(row, main, actions);
    appendTo(list, row);
  }
}

function openSavePresetDialog() {
  if (!config) {
    notice("No valid configuration loaded", "error");
    return;
  }
  const summary = $("saveLiveSummary");
  if (summary) {
    const b = $("brightness")?.value || lastStatus?.brightness || "?";
    let c = lastStatus?.animation?.color || "";
    try { c = normalizedColor("color", "colorHex", { sync: false }); } catch (_) {}
    summary.textContent = `Brightness ${b} · ${c ? `Solid ${c}` : "Live"}`;
  }
  populateSavePresetList();
  if ($("saveName")) $("saveName").value = "";
  const dialog = $("savePresetDialog");
  if (dialog && typeof dialog.showModal === "function") {
    dialog.showModal();
    if ($("saveName")) $("saveName").focus();
  }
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
    if (list) appendTo(list, makeEl("div", "empty-state", "No valid configuration loaded. Import a calibrated configuration in the System tab first."));
    if (schedule) appendTo(schedule, makeEl("div", "empty-state", "No valid configuration loaded."));
    return;
  }

  for (const id of ["brightness", "brightnessRange"]) {
    if ($(id)) {
      $(id).min = config.minimum_brightness;
      $(id).max = config.calibrated_ceiling;
    }
  }

  const locked = writesLocked(status);
  const presetOptions = config.presets.map(p => [p.name, p.name]);
  replaceOptions($("rulePreset"), presetOptions, "");
  replaceOptions($("defaultPreset"), [["None", ""], ...presetOptions], config.default_preset || "");

  if ($("presetCount")) $("presetCount").textContent = `${config.presets.length} saved`;
  if ($("tabScheduleCount")) $("tabScheduleCount").textContent = String(config.schedule.length);

  if (list) {
    if (!config.presets.length) {
      appendTo(list, makeEl("div", "empty-state", "No Presets yet. Adjust Live control and click Save as Preset."));
    } else {
      for (const preset of config.presets) {
        const isActive = status.active_preset && status.active_preset.toLowerCase() === preset.name.toLowerCase();
        const isDefault = config.default_preset && config.default_preset.toLowerCase() === preset.name.toLowerCase();
        const refs = presetReferences(preset.name);

        const row = makeEl("div", isActive ? "item-row item-row-active" : "item-row");
        const main = makeEl("div", "item-main");
        const chip = makeEl("span", "swatch-chip");
        if (chip.style && preset.animation?.color) chip.style.setProperty("--swatch", preset.animation.color);

        const info = makeEl("div", "item-info");
        const title = makeEl("div", "item-title");
        appendTo(title, makeEl("span", "", preset.name));
        if (isActive) appendTo(title, makePill("Active", "ok"));
        if (isDefault) appendTo(title, makePill("Default", "neutral"));

        const meta = makeEl("div", "item-meta", `Brightness ${preset.brightness} / ${config.calibrated_ceiling} · ${animationText(preset.animation)}`);
        appendTo(info, title, meta);
        appendTo(main, chip, info);

        const actions = makeEl("div", "item-actions");
        const useBtn = makeEl("button", isActive ? "btn-ghost btn-sm" : "btn-secondary btn-sm", isActive ? "Active" : "Activate");
        useBtn.type = "button";
        useBtn.disabled = Boolean(isActive);
        useBtn.onclick = () => action(
          () => api("/api/live", "POST", { action: "select_preset", preset: preset.name }),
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
          setAttr(delBtn, "title", `In use by: ${refs.join(", ")}`);
        }
        delBtn.onclick = async () => {
          const ok = await confirmModal({
            title: `Delete Preset "${preset.name}"?`,
            message: "This removes the saved Preset from Device storage.",
            okLabel: "Delete Preset",
            danger: true
          });
          if (!ok) return;
          await action(
            () => api("/api/presets", "POST", { action: "delete", name: preset.name }),
            { trigger: delBtn, successText: `Deleted "${preset.name}"` }
          );
        };

        appendTo(actions, useBtn, renameBtn, delBtn);
        appendTo(row, main, actions);
        appendTo(list, row);
      }
    }
  }

  if (schedule) {
    const sorted = [...config.schedule].sort((a, b) => a.start_minute - b.start_minute);
    if (!sorted.length) {
      appendTo(schedule, makeEl("div", "empty-state", "No Schedule rules defined. The Device uses the default Preset or manual Live control."));
    } else {
      for (const rule of sorted) {
        const time = formatMinute(rule.start_minute);
        const matched = config.presets.find(p => p.name.toLowerCase() === rule.preset.toLowerCase());
        const row = makeEl("div", "item-row");
        const main = makeEl("div", "item-main");
        appendTo(main, makeEl("span", "time-badge", time));
        if (matched?.animation?.color) {
          const chip = makeEl("span", "swatch-chip");
          if (chip.style) chip.style.setProperty("--swatch", matched.animation.color);
          appendTo(main, chip);
        }
        const info = makeEl("div", "item-info");
        appendTo(info, makeEl("div", "item-title", rule.preset));
        if (matched) {
          appendTo(info, makeEl("div", "item-meta", `Brightness ${matched.brightness} · ${animationText(matched.animation)}`));
        }
        appendTo(main, info);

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

        appendTo(actions, editBtn, delBtn);
        appendTo(row, main, actions);
        appendTo(schedule, row);
      }
    }
  }
}

async function refresh(forceConfig = false) {
  if (refreshing) {
    if (!forceConfig) return refreshing;
    await refreshing;
  }
  const run = (async () => {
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

    if (!isLiveBusy()) {
      if (status.animation?.color) syncColorInputs("color", "colorHex", status.animation.color);
      if (config) {
        const b = status.brightness ?? config.default_brightness ?? config.minimum_brightness;
        $("brightness").value = b;
        $("brightnessRange").value = b;
        setAttr($("brightnessRange"), "aria-valuetext", `${b} of ${config.calibrated_ceiling} ceiling`);
      }
    }

    renderStatus(status);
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
    if ($("renameDialog") && typeof $("renameDialog").close === "function") $("renameDialog").close();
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
    ? `Confirmed (ceiling ${parsed.calibrated_ceiling}, min ${parsed.minimum_brightness})`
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
  const dialog = $("confirmDialog");
  if (!dialog || typeof dialog.showModal !== "function") {
    startFirmwareUpload(file);
    return;
  }
  const sizeKb = file.size ? `${Math.round(file.size / 1024)} KiB` : "unknown size";
  return confirmModal({
    title: "Upload firmware image?",
    message: "The Device will verify the image, flash the inactive partition, and reboot automatically if accepted.",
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

for (const tab of document.querySelectorAll?.(".tab") || []) {
  tab.onclick = () => setActiveTab(tab.dataset.tab);
}
if ($("toastClose")) $("toastClose").onclick = () => setHidden($("toast"), true);
if ($("renameCancel")) $("renameCancel").onclick = () => $("renameDialog")?.close?.();
if ($("savePresetCancel")) $("savePresetCancel").onclick = () => $("savePresetDialog")?.close?.();

if ($("resume")) {
  $("resume").onclick = () => action(
    () => api("/api/live", "POST", { action: "resume_schedule" }),
    { trigger: $("resume"), successText: "Resumed Schedule" }
  );
}

// Live controls apply immediately to the Device
if ($("brightnessRange")) {
  $("brightnessRange").oninput = () => {
    $("brightness").value = $("brightnessRange").value;
    setAttr($("brightnessRange"), "aria-valuetext", `${$("brightness").value} of ${config?.calibrated_ceiling ?? 255} ceiling`);
    scheduleLiveSend(90);
  };
  $("brightnessRange").onchange = () => {
    $("brightness").value = $("brightnessRange").value;
    sendLiveNow({ strict: true, syncColor: true });
  };
}

if ($("brightness")) {
  $("brightness").oninput = () => {
    $("brightnessRange").value = $("brightness").value;
    scheduleLiveSend(120);
  };
  $("brightness").onchange = () => sendLiveNow({ strict: true, syncColor: true });
}

if ($("color")) {
  $("color").oninput = () => {
    const upper = $("color").value.toUpperCase();
    if ($("colorHex")) $("colorHex").value = upper;
    updateSwatchSelection(upper);
    scheduleLiveSend(90);
  };
  $("color").onchange = () => sendLiveNow({ strict: true, syncColor: true });
}

if ($("colorHex")) {
  $("colorHex").oninput = () => {
    try {
      const hex = parseHexColor($("colorHex").value);
      if ($("color")) $("color").value = hex.toLowerCase();
      updateSwatchSelection(hex);
      return sendLiveNow({ strict: false, syncColor: true });
    } catch (_) {}
  };
  $("colorHex").onchange = () => sendLiveNow({ strict: true, syncColor: true });
}

for (const button of document.querySelectorAll?.(".swatch") || []) {
  button.onclick = () => {
    syncColorInputs("color", "colorHex", button.dataset.color);
    sendLiveNow({ strict: true, syncColor: true });
  };
}

if ($("openSavePreset")) $("openSavePreset").onclick = () => openSavePresetDialog();
if ($("saveNewPresetForm")) {
  $("saveNewPresetForm").onsubmit = e => {
    e.preventDefault();
    saveCurrentToPreset($("saveName").value, false, $("savePreset"));
  };
}
if ($("savePreset")) {
  $("savePreset").onclick = e => {
    if (!e) return saveCurrentToPreset($("saveName").value, false, $("savePreset"));
  };
}

if ($("renameForm")) {
  $("renameForm").onsubmit = e => { e.preventDefault(); submitRename(); };
}
if ($("rename")) $("rename").onclick = e => { if (!e) return submitRename(); };

if ($("putRuleForm")) {
  $("putRuleForm").onsubmit = e => { e.preventDefault(); putScheduleRule(); };
}
if ($("putRule")) $("putRule").onclick = e => { if (!e) return putScheduleRule(); };
if ($("cancelRuleEdit")) $("cancelRuleEdit").onclick = () => cancelScheduleEdit();

if ($("defaultPresetForm")) {
  $("defaultPresetForm").onsubmit = e => { e.preventDefault(); saveDefaultPreset(); };
}
if ($("setDefault")) $("setDefault").onclick = e => { if (!e) return saveDefaultPreset(); };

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

refresh().catch(error => notice(error.message, "error"));
setInterval(() => {
  if (!document.hidden) refresh().catch(() => {});
}, 5000);
