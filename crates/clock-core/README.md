# clock-core integration

This crate is host-testable and has no ESP-IDF dependencies. `config` owns the
version 1 JSON schema, validation, Preset operations, live-state records, and
debounced write tracking. `profiles` provides the recorded wiring; their
ceilings are **uncalibrated placeholders**, not safe output settings. Measure
the actual Device and set `calibration_confirmed` only after calibration.

`render::display_mask` and `render::render` return fresh
buffers. Invalid configuration, invalid time, or unsafe requested settings fail
off. RGB colors must have a channel at 255. Brightness is an integer from 1 to
100; rendering maps it to the configured raw minimum and calibrated ceiling.
The raw minimum is at least 2, keeping the green channel of fault orange
(`#FF8000`) nonzero after integer truncation. Built-in Animations
live under `animation` behind a shared `Animation` trait and static
`ANIMATIONS` registry, consuming physical `(x, y)` and digit/segment/glyph
geometry from `geometry::DisplayGeometry`. Unknown-time startup uses the
built-in `wipe` Animation with fixed startup parameters (`speed: 50`,
`spread: 100`) and `startup_brightness`. The output colors are RGB; the driver
applies the configured strip color order.

Wipe and Color Loop accept a `colors` gradient Parameter with 2–7 ordered stops.
Color Loop changes all illuminated Pixels together, like Wipe with zero spread:
`{"stops":[{"position":0,"color":"#FF0000"},{"position":50,"color":"#0000FF"}]}`.
Positions are unique integers from 0–100 around a loop; 0 and 100 are the
same point and cannot both contain stops. The last stop blends
back to the first. Colors obey the same normalization rule as other Animation
colors.

`device_state::DeviceState` owns transactional configuration/Preset mutations,
live-state journal coordination, debounced persistence (`LiveStateWriter`), and
pending-verification write gating behind the narrow `BlobStore` seam (NVS in
firmware, fault-injecting in-memory store in tests). `render::DisplayRenderer`
accepts a `ValidatedConfig`, owns startup-versus-live fallback, reuses its
frame buffer, and gates unchanged frames without re-running JSON validation.
`ota::receive_update` owns app-image prefix/size validation, chunked streaming,
and abort-on-error cleanup behind the `OtaTarget` seam.

`schedule::Controller` starts without a selection until `update(Some(utc))`
receives trustworthy Unix seconds; `update(None)` restores startup behavior.
It resolves Schedule boundaries with `time`'s Mountain POSIX timezone rules.
The controller rejects scheduled configurations with a different timezone;
another timezone requires another explicit resolver rather than silently using
Mountain rules. For zero rules, callers must supply the validated live-state
record at boot and use `LiveStateWriter` to debounce changes; its suggested
default is `DEFAULT_LIVE_STATE_DEBOUNCE` (three seconds). Call `mark_written`
only after a successful write.

Configuration/Preset operations update an in-memory candidate atomically.
For persistent commits, clone the controller, apply the operation, persist the
candidate, and only then publish the new snapshot. A rename may also change
the separate live-state record: storage must coordinate or recover the two
records across interrupted writes; this pure crate does not provide NVS
transactions. A direct configuration import clears the in-memory live state;
the caller must also clear the persisted record.

`fault::FaultTracker` accepts monotonic `Duration` values. Pass a retained NTP
age only when its continuity is qualified, and report each successful NTP sync
to the tracker. Time-source qualification and reset-reason classification are
the platform's responsibility; wall-clock corrections must not be used as
fault ages. Wire `FaultStatus::has_active_fault()` into rendering.

`provisioning` defines the planned USB WiFi wire protocol; the scaffold does
not yet receive it. A command is one LF-terminated line, at most 1024 bytes
before LF: `ESPCLOCK-WIFI ` followed by a JSON object containing exactly
`ssid` and `password`. SSIDs contain 1–32 UTF-8 bytes without control
characters; passwords are empty for an open network or 8–63 printable ASCII
bytes. JSON escaping applies. A frame must finish within five seconds.
Timed-out and oversized frames are discarded through the next LF.

Responses are LF-terminated `ESPCLOCK-WIFI-RES ` lines containing
`{"ok":true}` or `{"ok":false,"error":"..."}`. Fixed error codes are
`invalid`, `too_long`, `timeout`, and `storage_failure`. The host and Device
must ignore unrelated UART lines, and neither may log or echo credentials.
The command encoder, parsers, and bounded receiver live in this crate so both
sides use the same framing and validation.
