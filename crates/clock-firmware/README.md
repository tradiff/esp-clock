# Device firmware interfaces

The HTTP server is unauthenticated and is intended only for a trusted LAN.
Do not expose it to the internet. Credentials are provisioned over UART only;
configuration export contains neither credentials nor the separate live state.
Hardware commissioning, pixel mapping, power calibration, rollback, and
concurrency must be verified on the actual Device before deployment.
The Device has no independent strip-power cutoff: after a driver failure,
clearing is best effort and an earlier frame may remain latched.

The bedroom Device's front diffusers strongly attenuate blue and make white
look orange. Check color at an exposed Pixel before changing driver timing or
color correction; appearance through the diffuser does not establish wire values.

Pixel output uses Espressif's WS2812 SPI-DMA backend on SPI2 and the configured
data pin (GPIO17 by default). Unchanged frames are not retransmitted.

Brightness in configuration, HTTP JSON, and the admin UI is 1–100. It maps to
the configured raw minimum and calibrated ceiling when rendering.
Earlier raw-scale values are not converted: values above 100 invalidate the
configuration, and other values now have a different meaning. Reconfigure
Brightness before upgrading or downgrading to firmware using the other scale.

## HTTP

JSON requests require `Content-Type: application/json`, a nonzero
`Content-Length`, and no transfer encoding. Errors return HTTP 400 and
`{"ok":false,"error":"..."}`; successful mutation requests return
`{"ok":true}` unless noted otherwise. No endpoint enables CORS.

- `GET /`, `/app.css`, `/app.js`, `/pixels.js`, `/mapping.js`: embedded dark-only administration UI.
- `GET /api/animations`: JSON array describing every registered Animation (`id`,
  `name`, and typed `params` with defaults, integer bounds, or enum options).
- `GET /api/status`: JSON object with `hostname`, `utc` (Unix seconds or null),
  `local_time` (`HH:MM` or null), `time_source` (`ntp`, `retained`, or
  `untrustworthy`), `last_ntp_age_seconds` (integer or null), `ntp_succeeded`,
  `wifi` (`connected`, `ip`, `rssi`, `mdns_hostname`, `disconnected_seconds`), `faults`
  (`wifi_disconnected`, `untrustworthy_time`, `stale_ntp`), `display`
  (`configured`, `error`, `driver_error`), `active_preset`, `brightness`,
  `animation`, `schedule` (`rule_count`, `override`, `next_boundary_utc`), and
  `firmware` (`version`, `partition`, `ota_state_known`, `pending_verify`,
  `confirmed`, `boot_health`).
- `GET /api/config`: redacted version-1 configuration; returns 404 if no valid
  configuration is loaded.
- `PUT /api/config`: complete configuration JSON, maximum 32768 bytes. The
  entire candidate must validate and the storage write must succeed before
  activation. An import resets live selection and reevaluates the Schedule or
  default. Scheduled configurations currently require the default Mountain
  timezone. GPIO1 and GPIO3 are reserved for UART0 provisioning.
- `PUT /api/mapping`: `{"expected_strip":{...},"mapping":{"digits":[...],"colon":[...]}}`,
  maximum 66560 bytes (bounded to allow the expected and new mappings).
  `expected_strip` must match the current saved `strip`.
  Only digit and colon ranges are replaced; all other settings are preserved.
  The full candidate must pass the existing calibration, bounds, overlap, and
  nonempty-group checks before it is saved. As with configuration import, saving
  resets live selection to the default or Schedule.
- `POST /api/mapping-test`: maximum 66560 bytes. Requires a valid, calibrated
  saved configuration and known OTA state with no candidate pending verification.
  Choose one of:
  - `{"action":"start","owner":"browser-token","update":{"expected_strip":{...},"mapping":{"digits":[...],"colon":[...]}},"group":0,"range":0,"mode":"solid"}`
  - `{"action":"stop","owner":"browser-token"}`
  - `{"action":"renew","owner":"browser-token"}`
  - `{"action":"resume","owner":"browser-token"}`
  Groups 0–27 are digit segments A–G, leftmost digit first; groups 28 and 29 are
  the upper and lower colon dots respectively.
  `range` is a zero-based range index, or null for the whole group.
  Mode is `solid` or `dot`. A dot visits Pixel indexes from `start` toward `end`,
  ascending or descending, at one Pixel every 300 ms. Tests use only red at Brightness 50
  on the calibrated 1–100 scale, never exceeding the validated ceiling, for at
  most ten seconds after the last start or renewal. The candidate
  mapping must fully validate; tests cannot change GPIO, Pixel count, calibration,
  or stored settings. The display task remains the sole driver owner.
  Another owner cannot start, stop, or resume an unexpired test. After expiry,
  any owner can take over or resume. Owners are 1–64 ASCII letters, digits, or
  hyphens; they prevent accidental interference, not unauthorized access.
  Only the current owner can renew an unexpired test. Renewal extends the timeout
  without restarting the dot phase; an expired test must be started again.
  Responses include `ok`, `elapsed_ms` since start, and `remaining_ms`, allowing
  the web preview to follow the Device phase.
  Stop and expiry clear output and leave the clock paused until explicit resume
  or reboot. Configuration, Preset, and live-control requests are blocked
  while paused. OTA remains available during mapping mode, subject to the normal
  image validation and candidate-verification rules; reboot exits mapping mode.
  Driver errors still require recovery; clearing is best effort.
  Status includes `mapping_test` with `paused` and `remaining_ms`.
- mDNS accepts a single ASCII DNS hostname label, optionally followed by
  `.local`; other stored hostname forms advertise as `esp-clock.local`.
- `GET /api/template/bedroom`, `GET /api/template/living-room`: reference
  configuration JSON. Both are uncalibrated and cannot enable output until a
  measured ceiling is set and calibration is confirmed.
- `POST /api/live`: maximum 2048 bytes. Choose one of:
  - `{"action":"select_preset","preset":"Name"}`
  - `{"action":"ad_hoc","brightness":2,"animation":{"id":"solid","speed":50,"params":{"color":"#FF0000"}}}`
  - `{"action":"resume_schedule"}`
  - `{"action":"save_to_preset","name":"Name","overwrite":false}`
- `POST /api/presets`: maximum 2048 bytes. Choose one of:
  - `{"action":"put","preset":{"name":"Name","brightness":2,"animation":{"id":"solid","speed":50,"params":{"color":"#FF0000"}}},"overwrite":false}`
  - `{"action":"rename","old":"Old name","new":"New name"}`
  - `{"action":"delete","name":"Name"}`
  Names are JSON values, never path components. A Preset referenced by the
  Schedule, default, or current live selection cannot be deleted.
- `POST /api/ota`: raw app-only `app.bin`, with
  `Content-Type: application/octet-stream` and an exact `Content-Length` no
  larger than the inactive application partition. Transfer encoding is not
  supported. The Device checks the application header and chip compatibility,
  streams to the inactive partition, and checks the complete image and length.
  Success is `{"ok":true,"rebooting":true}`, followed by a delayed restart.
  Never upload `fullrecovery.bin`.
- `POST /api/reboot`: send `{}` as JSON. Returns
  `{"ok":true,"rebooting":true}`, then restarts.

While a candidate image is pending verification, configuration and Preset
definition writes are rejected and debounced live-state writes are postponed;
WiFi credentials remain independent. NVS is never automatically erased.
Configuration updates use a temporary live-state recovery record in the same
live-state blob so interruption between the two blob writes can restore a
state compatible with whichever configuration survived.

## Mapping editor

The live clock preview and Mapping tab share the same individual-Pixel geometry,
including multiple ranges per segment and their direction. The clock preview uses
the saved mapping; the Mapping tab uses its local draft. Animation colors are
computed per Pixel rather than at each segment's midpoint.

The Mapping tab edits digit segments and colon ranges in a local draft, including
adding/removing/reordering ranges, inclusive endpoints, and individual range direction.
Move up/down preserves the selected physical range and changes only the draft
until Save mapping. Range order determines the preview lanes within each segment.
Range endpoints encode direction: `20–25` and `25–20` address the same Pixels in
opposite directions. Reverse swaps the two inputs. Saved configurations containing
`reversed` still load with their direction preserved; exports use endpoints only.
Every digit segment and at least one colon dot must have a range before saving;
incomplete drafts are allowed. Unassigned Pixels remain spares. Colon dots are
independent segments with their own ranges: `colon: [[upper ranges], [lower ranges]]`.
Existing saved flat colon ranges still load using their previous upper/lower split;
exports and saves use the explicit two-group form. No extra ranges are added.

Opening Mapping only edits a local draft. Enter mapping mode explicitly using the
toggle at the top to send the preview test to the physical Device. The browser
preview always runs while Mapping is visible, regardless of mapping mode or
Device connectivity. Tests show a moving dot or all Pixels of the selected range,
or moving dots on the whole group, including segments absent from the current
time. Moving dots synchronize to Device timing while its test is active and run
locally otherwise. Colon ranges are vertical strips in both web previews.
Each range's Pixels evenly fill the segment length, and its strips evenly share
the segment thickness, with narrow gaps between cells. A single Pixel fills its
entire lane in both the normal clock preview and Mapping.
Selection and valid draft
changes update the test; invalid drafts stop output without exiting the mode.
Mapping mode persists across the UI tabs. While the browser page is visible,
it renews the lease every three seconds. Hiding the browser page stops its test;
the ten-second Device timeout covers disconnects.
Exit mapping mode restores clock output and keeps the draft, without navigating
away. The same exit action is available in the banner on other tabs. Saving the
mapping exits the mode and returns to Control. Firmware upload stops browser
renewals without requiring a manual mode exit; reboot restores normal operation.
Save is explicit, and a stale draft cannot overwrite a changed saved strip.
Brightness calibration is neither confirmed nor modified by this editor.

Host-side UI tests: `node --test crates/clock-firmware/tests/*.test.cjs`.

## UART0 WiFi provisioning

UART0 uses 115200 baud, 8 data bits, no parity, and one stop bit. After opening
the port and allowing any reset/boot output to settle, send an empty LF to
resynchronize, then one line terminated by LF (CRLF also accepted):

```text
ESPCLOCK-WIFI {"ssid":"...","password":"..."}
```

The maximum is 1024 bytes before the line ending; the whole frame must arrive
within five seconds. SSIDs are 1–32 UTF-8 bytes with no control characters.
Passwords are empty for an open network, otherwise 8–63 printable ASCII bytes.
Password-protected networks must support WPA2 or newer.
The receiver discards oversized or timed-out frames through the next LF and
does not echo input. Responses are one line:

```text
ESPCLOCK-WIFI-RES {"ok":true}
ESPCLOCK-WIFI-RES {"ok":false,"error":"invalid"}
```

Errors are `invalid`, `too_long`, `timeout`, or `storage_failure`. A success
saves only the credential blob and requests a WiFi reconnect. A host must
ignore unrelated boot and log lines and must never print credential-bearing
commands. Opening a serial port can reset a Device.
