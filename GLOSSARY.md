# ESP Clock

Domain vocabulary for the pixel-strip clock device: what illuminates, how it looks, and how it is selected over time.

## Language

**Device**:
One ESP32-based pixel-strip clock unit running this firmware, with its own persisted configuration and credentials.
_Avoid_: Clock (for the hardware unit), board, node

**Pixel**:
One individually addressable light element on a **Device** strip.
_Avoid_: LED

**Time mask**:
The set of **Pixel** elements required to depict the current time, determined solely by clock time.

**Display mask**:
The sole set of illuminated **Pixel** elements (all others stay off): the **Time mask** when time is trustworthy, or the four middle-segment hyphens while awaiting trustworthy time, plus the colon when a fault is active.

**Animation**:
A static or changing pattern of nonblack colors—including a single solid color—applied to the **Display mask**.
Controls color only, leaving **Display mask** membership and **Brightness** untouched.
_Avoid_: Effect

**Brightness**:
The numerical intensity applied to the **Display mask**, independent of **Animation**.
Values represent a raw numeric scale rather than equal perceived luminance across hues.

**Fault color override**:
A steady orange color on the colon indicating an active fault, taking precedence over **Animation** while obeying **Brightness**.

**Preset**:
A saved combination of **Brightness** and **Animation**, uniquely identified by its display name.
A **Device** may have an active **Preset** or none—such as after ad-hoc **Brightness** or **Animation** changes, or when none are defined.
_Avoid_: Appearance, mode

**Schedule**:
Zero or more daily local-time rules that derive the active **Preset** from the current local time.
_Avoid_: Timer, macro
