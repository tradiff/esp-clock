"use strict";

const $ = id => document.getElementById(id);
let config = null;
let lastConfigEpoch = null;
let liveDirty = false;
let refreshing = null;

function notice(text) {
  $("notice").textContent = text;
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

async function action(fn, resetLive = false) {
  try {
    await fn();
    if (resetLive) liveDirty = false;
    notice("Saved");
    await refresh(true);
  } catch (error) {
    notice(error.message);
  }
}

function putText(parent, text) {
  const paragraph = document.createElement("p");
  paragraph.textContent = text;
  parent.append(paragraph);
}

function animationText(animation) {
  return animation?.type === "solid" ? `Solid ${animation.color}` : "startup";
}

function parseHexColor(raw) {
  const trimmed = String(raw || "").trim();
  const hex = trimmed.startsWith("#") ? trimmed : `#${trimmed}`;
  if (!/^#[0-9a-fA-F]{6}$/.test(hex)) throw Error("Enter a #RRGGBB Animation color");
  return hex.toUpperCase();
}

function syncColorInputs(pickerId, hexId, value) {
  const hex = parseHexColor(value);
  $(pickerId).value = hex.toLowerCase();
  if ($(hexId)) $(hexId).value = hex;
  return hex;
}

function bindColorInputs(pickerId, hexId, markDirty) {
  if ($(pickerId)) $(pickerId).oninput = () => {
    if (markDirty) liveDirty = true;
    if ($(hexId)) $(hexId).value = $(pickerId).value.toUpperCase();
  };
  if ($(hexId)) $(hexId).oninput = () => {
    if (markDirty) liveDirty = true;
    try { $(pickerId).value = parseHexColor($(hexId).value).toLowerCase(); } catch (_) {}
  };
}

function normalizedColor(pickerId, hexId) {
  const raw = $(hexId)?.value?.trim() ? $(hexId).value : $(pickerId).value;
  const value = parseHexColor(raw);
  const channels = [1, 3, 5].map(offset => parseInt(value.slice(offset, offset + 2), 16));
  const maximum = Math.max(...channels);
  if (!maximum) throw Error("Choose a nonblack Animation color");
  const normalized = `#${channels.map(channel => Math.round(channel * 255 / maximum).toString(16).padStart(2, "0")).join("")}`.toUpperCase();
  syncColorInputs(pickerId, hexId, normalized);
  return normalized;
}

function replaceOptions(select, options, initial) {
  if (document.activeElement === select && select.options.length) return;
  const previous = select.options.length ? select.value : initial;
  select.replaceChildren();
  for (const [label, value] of options) select.add(new Option(label, value));
  if ([...select.options].some(option => option.value === previous)) select.value = previous;
}

function renderConfig(status) {
  const list = $("presets");
  const schedule = $("schedule");
  list.replaceChildren();
  schedule.replaceChildren();
  if (!config) {
    for (const id of ["livePreset", "rulePreset", "ruleList", "defaultPreset"]) $(id).replaceChildren();
    return;
  }
  for (const id of ["brightness", "brightnessRange", "presetBrightness"]) {
    $(id).min = config.minimum_brightness;
    $(id).max = config.calibrated_ceiling;
  }
  const presets = config.presets.map(preset => {
    putText(list, `${preset.name} · Brightness ${preset.brightness} · ${animationText(preset.animation)}`);
    return [preset.name, preset.name];
  });
  replaceOptions($("livePreset"), presets, status.active_preset);
  replaceOptions($("rulePreset"), presets, "");
  replaceOptions($("defaultPreset"), [["None", ""], ...presets], config.default_preset || "");
  const rules = config.schedule.map(rule => {
    const time = `${String(Math.floor(rule.start_minute / 60)).padStart(2, "0")}:${String(rule.start_minute % 60).padStart(2, "0")}`;
    const label = `${time} → ${rule.preset}`;
    putText(schedule, label);
    return [label, String(rule.start_minute)];
  });
  replaceOptions($("ruleList"), rules, "");
  putText(schedule, `Default Preset: ${config.default_preset || "none"}`);
}

async function refresh(forceConfig = false) {
  if (refreshing) {
    if (!forceConfig) return refreshing;
    await refreshing;
  }
  const run = (async () => {
    const status = await api("/api/status");
    const out = $("status");
    out.replaceChildren();
    putText(out, `${status.hostname} · ${status.local_time || "time unavailable"} · ${status.time_source}`);
    const age = status.last_ntp_age_seconds === null ? "unknown" : `${status.last_ntp_age_seconds} seconds`;
    const wifi = status.wifi.connected
      ? `${status.wifi.ip || "connected"} · RSSI ${status.wifi.rssi}`
      : `disconnected (${status.wifi.disconnected_seconds}s)`;
    putText(out, `NTP succeeded: ${status.ntp_succeeded ? "yes" : "no"} · NTP age: ${age} · WiFi: ${wifi}`);
    if (status.wifi.mdns_hostname) putText(out, `mDNS: ${status.wifi.mdns_hostname}`);
    const active = status.brightness === null ? "Startup" : status.active_preset || "None (ad-hoc)";
    putText(out, `Active Preset: ${active} · Brightness: ${status.brightness ?? "startup"} · Animation: ${animationText(status.animation)}`);
    const nextBoundary = status.schedule.next_boundary_utc === null
      ? "none" : new Date(status.schedule.next_boundary_utc * 1000).toISOString();
    putText(out, `Schedule: ${status.schedule.rule_count} rules · override: ${status.schedule.override ? "active" : "none"} · next boundary UTC: ${nextBoundary}`);
    putText(out, `Firmware ${status.firmware.version} · partition: ${status.firmware.partition || "unknown"} · boot health: ${status.firmware.boot_health} · pending confirmation: ${status.firmware.pending_verify} · confirmed: ${status.firmware.confirmed}`);
    for (const [key, label] of Object.entries({
      wifi_disconnected: "WiFi disconnected for at least 60 seconds",
      untrustworthy_time: "Time has been untrustworthy for at least 60 seconds",
      stale_ntp: "NTP correction is more than three hours old"
    })) {
      if (status.faults[key]) putText(out, label);
    }
    if (!status.display.configured) putText(out, "New pixel output disabled: configuration missing, invalid, or uncalibrated. An earlier frame may remain latched.");
    if (status.display.error) putText(out, status.display.error);
    if (status.display.driver_error) putText(out, status.display.driver_error);
    if (!liveDirty) {
      if (status.animation?.color) syncColorInputs("color", "colorHex", status.animation.color);
    }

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
    }
    if (config && !liveDirty) {
      $("brightness").value = status.brightness ?? config.default_brightness ?? config.minimum_brightness;
      $("brightnessRange").value = $("brightness").value;
    }
  })();
  refreshing = run;
  try {
    await run;
  } finally {
    if (refreshing === run) refreshing = null;
  }
}

$("selectPreset").onclick = () => action(() => api("/api/live", "POST", { action: "select_preset", preset: $("livePreset").value }), true);
$("resume").onclick = () => action(() => api("/api/live", "POST", { action: "resume_schedule" }), true);
$("brightnessRange").oninput = () => { liveDirty = true; $("brightness").value = $("brightnessRange").value; };
$("brightness").oninput = () => { liveDirty = true; $("brightnessRange").value = $("brightness").value; };
bindColorInputs("color", "colorHex", true);
bindColorInputs("presetColor", "presetColorHex", false);
for (const button of document.querySelectorAll?.(".swatch") || []) {
  button.onclick = () => {
    liveDirty = true;
    syncColorInputs("color", "colorHex", button.dataset.color);
  };
}
$("apply").onclick = () => action(() => {
  if ($("brightness").value === "") throw Error("Enter a Brightness value");
  const brightness = Math.max(Number($("brightness").min), Math.min(Number($("brightness").max), Number($("brightness").value)));
  return api("/api/live", "POST", { action: "ad_hoc", brightness, animation: { type: "solid", color: normalizedColor("color", "colorHex") } });
}, true);
$("savePreset").onclick = () => action(() => api("/api/live", "POST", { action: "save_to_preset", name: $("saveName").value, overwrite: $("overwrite").checked }));
$("rename").onclick = () => action(() => api("/api/presets", "POST", { action: "rename", old: $("oldName").value, new: $("newName").value }));
$("delete").onclick = () => action(() => api("/api/presets", "POST", { action: "delete", name: $("deleteName").value }));
$("putPreset").onclick = () => action(() => {
  if ($("presetBrightness").value === "") throw Error("Enter a Brightness value");
  return api("/api/presets", "POST", { action: "put", preset: { name: $("presetName").value, brightness: Number($("presetBrightness").value), animation: { type: "solid", color: normalizedColor("presetColor", "presetColorHex") } }, overwrite: $("presetOverwrite").checked });
});

function candidate() {
  if (!config) throw Error("No valid configuration");
  return JSON.parse(JSON.stringify(config));
}
$("putRule").onclick = () => action(() => {
  const current = candidate();
  const parts = $("ruleTime").value.split(":").map(Number);
  if (parts.length !== 2 || parts.some(Number.isNaN)) throw Error("Choose a start time");
  const minute = parts[0] * 60 + parts[1];
  current.schedule = current.schedule.filter(rule => rule.start_minute !== minute);
  current.schedule.push({ start_minute: minute, preset: $("rulePreset").value });
  return api("/api/config", "PUT", current);
});
$("deleteRule").onclick = () => action(() => {
  const current = candidate();
  if ($("ruleList").value === "") throw Error("Choose a rule");
  current.schedule = current.schedule.filter(rule => rule.start_minute !== Number($("ruleList").value));
  return api("/api/config", "PUT", current);
});
$("setDefault").onclick = () => action(() => {
  const current = candidate();
  current.default_preset = $("defaultPreset").value || null;
  return api("/api/config", "PUT", current);
});

async function load(path) {
  try {
    $("config").value = JSON.stringify(await api(path), null, 2);
    notice("Loaded into editor; not saved");
  } catch (error) {
    notice(error.message);
  }
}
$("bedroom").onclick = () => load("/api/template/bedroom");
$("living").onclick = () => load("/api/template/living-room");
$("load").onclick = () => load("/api/config");
$("import").onclick = () => action(() => api("/api/config", "PUT", JSON.parse($("config").value)));
$("export").onclick = async () => {
  try {
    const data = await api("/api/config");
    const link = document.createElement("a");
    link.href = URL.createObjectURL(new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }));
    link.download = "device-config.json";
    link.click();
    URL.revokeObjectURL(link.href);
  } catch (error) {
    notice(error.message);
  }
};
$("upload").onclick = () => {
  const file = $("firmware").files[0];
  if (!file) { notice("Choose app.bin first"); return; }
  $("upload").disabled = true;
  const request = new XMLHttpRequest();
  request.open("POST", "/api/ota");
  request.setRequestHeader("Content-Type", "application/octet-stream");
  request.upload.onprogress = event => {
    if (event.lengthComputable) $("progress").value = 100 * event.loaded / event.total;
  };
  request.onload = () => {
    if (request.status === 200) {
      $("uploadStatus").textContent = "Update accepted; Device is rebooting.";
    } else {
      let error = request.responseText;
      try { error = JSON.parse(error).error || error; } catch (_) {}
      $("uploadStatus").textContent = `Update failed: ${error}`;
    }
  };
  request.onerror = () => { $("uploadStatus").textContent = "Upload failed"; };
  request.onloadend = () => { $("upload").disabled = false; };
  try { request.send(file); } catch (error) {
    $("upload").disabled = false;
    $("uploadStatus").textContent = `Upload failed: ${error.message}`;
  }
};
$("reboot").onclick = async () => {
  try {
    await api("/api/reboot", "POST", {});
    notice("Device is rebooting");
  } catch (error) {
    notice(error.message);
  }
};
refresh().catch(error => notice(error.message));
setInterval(() => {
  if (!document.hidden) refresh().catch(() => {});
}, 5000);
