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

- `GET /`, `/app.css`, `/app.js`: embedded dark-only administration UI.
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
