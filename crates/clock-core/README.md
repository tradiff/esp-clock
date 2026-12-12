# Clock core integration

`clock-core` contains the host-testable clock logic. It has no ESP-IDF
dependencies.

The reference Device profiles contain uncalibrated Brightness ceilings. Measure
the actual Device and confirm calibration before enabling Pixel output.
Invalid configuration or time keeps output off. The calibrated ceiling limits
Brightness, including the fault color override.

The animation catalog describes built-in Animations, their Parameters, and
defaults. The firmware exposes the same catalog through `/api/animations`.
Gradient Parameters use the key `gradient` and label **Gradient**, with either a built-in reference, such as
`{"palette":"sunset"}`, or `{"stops":[{"position":0,"color":"#FF0000"},{"position":50,"color":"#0000FF"}]}`.
Built-in definitions use the same positioned stops and are exposed through
`/api/palettes`. Catalog references retain their identity in Presets and live state;
unknown IDs and objects containing both forms are rejected.

Custom gradients contain two to seven ordered color stops. Positions range
from 0 to 100 around a loop. Positions 0 and 100 represent the same point, so
only one can contain a stop. The last stop blends back to the first.

Configuration and Preset changes must validate before activation. Persist a
candidate before publishing it. Coordinate the configuration and live-state
records so an interrupted write can recover a matching pair. A configuration
import clears live state.

Schedules require the configured Mountain timezone. Time and fault tracking
depend on trustworthy time-source data and monotonic elapsed time.

See the [firmware interface reference](../clock-firmware/README.md) for HTTP and
USB provisioning.
