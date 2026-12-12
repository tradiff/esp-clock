# ESP Clock

Custom Rust (`std` on ESP-IDF) firmware for four-digit, seven-segment pixel-strip **Devices**.

## References

- [GLOSSARY.md](GLOSSARY.md) — Read before naming, designing, or editing anything touching pixels, masks, animations, brightness, faults, presets, or schedules; follow its canonical terms and `_Avoid_` list.

## UX priority

Design desktop-first: desktop drives most layout and interaction decisions. Keep the UI usable on phones, with phone optimization secondary to the desktop experience.

## Guardrails

- **Live devices:** Never write configuration, flash firmware, run deploy/provisioning tasks (`deploy-usb`, `deploy-ota`, `provision-wifi`), or open the USB serial port (which can reset the Device) without explicit user authorization for that action.
- **Electrical safety:** Treat calibrated brightness ceilings and pixel-layout validation as hard safety bounds; keep outputs off rather than driving an unvalidated layout or exceeding power limits.
