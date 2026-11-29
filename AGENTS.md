# ESP Clock

Custom ESP32 firmware for four-digit, seven-segment pixel-strip clocks.

## References

- [GLOSSARY.md](GLOSSARY.md) — Read before naming, designing, or editing anything touching pixels, masks, animations, brightness, faults, presets, or schedules; follow its canonical terms and `_Avoid_` list.

## Guardrails

- **Live clocks:** Never write configuration, flash firmware, or open the USB serial port (which can reset the board) without explicit user authorization for that action.
- **Electrical safety:** Treat calibrated brightness ceilings and pixel-layout validation as hard safety bounds; keep outputs off rather than driving an unvalidated layout or exceeding power limits.
