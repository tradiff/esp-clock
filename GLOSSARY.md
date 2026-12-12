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
During normal clock operation, the sole set of illuminated **Pixel** elements (all others stay off): the **Time mask** when time is trustworthy, or the four middle-segment hyphens while awaiting trustworthy time, plus the colon when a fault is active.

**Mapping test**:
A temporary diagnostic display of selected **Pixel** ranges within **Mapping mode**, independent of the **Time mask**, used to identify their physical segment and direction. It is not an **Animation**.

**Mapping mode**:
An explicitly entered **Device** state for inspecting **Pixel** mappings instead of showing the time. Exiting restores normal clock output without saving mapping changes.

**Colon dot**:
The upper or lower colon segment. Each **Colon dot** has its own ordered **Pixel** ranges, independently of the other dot.

**Animation**:
A built-in static or changing pattern of nonblack colors—including a single solid color—applied to the **Display mask**.
Controls color only, leaving **Display mask** membership and **Brightness** untouched.
_Avoid_: Effect

**Parameter**:
A typed, user-editable input defined by a specific **Animation** (such as a color or integer), distinct from **Brightness** and **Speed**.
_Avoid_: Variable, option, setting

**Gradient**:
A looping sequence of positioned color stops, supplied as custom stops or a built-in palette reference.
The **Gradient** Parameter uses the key `gradient` and type `gradient`.

**Speed**:
A common numerical pacing setting controlling how fast a changing **Animation** advances over time, separate from **Parameter** values and **Brightness**.
_Avoid_: Rate, tempo, FPS

**Transition**:
Visual behavior governing how the **Display mask** changes from one displayed value to the next (for example, changing a digit from `1` to `2`).
Distinct from **Animation** and out of scope for this firmware.

**Brightness**:
The numerical intensity applied to the **Display mask**, independent of **Animation**.
Values run from 1 to 100 across the **Device**'s calibrated range, rather than representing equal perceived luminance across hues.

**Fault color override**:
A steady orange color on the colon indicating an active fault, taking precedence over **Animation** while obeying **Brightness**.

**Preset**:
A saved combination of **Brightness** and a configured **Animation** (its **Speed** and **Parameter** values), uniquely identified by its display name.
A **Device** may have an active **Preset** or none—such as after ad-hoc **Brightness** or **Animation** changes, or when none are defined.
_Avoid_: Appearance, mode

**Schedule**:
Zero or more daily local-time rules that derive the active **Preset** from the current local time.
_Avoid_: Timer, macro
