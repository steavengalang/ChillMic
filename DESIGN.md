# Design: Channel strip

ChillMic looks like one channel of a broadcast mixing desk: a single hardware
module with a big lit power button, LED meter ladders, a rotary reduction knob,
and engraved labels. It is an instrument, not a settings form.

## Principles

- **One module, scaled.** The UI is designed at a fixed 760 x 600 point canvas
  and scaled uniformly to fit the window (zoom 0.7x .. 2.4x), then centered.
  Maximized or fullscreen makes the module larger, never stretched or empty.
- **State is light.** The only saturated color means "clean signal is live".
  Off = unlit hardware, not grey text.
- **Engraved, not labeled.** Section labels are small, uppercase, letter-spaced,
  low-contrast, like silkscreen on metal.

## Color

Restrained: graphite neutrals + one signal color.

| Role | Value |
|---|---|
| Room (window background) | `#0E1013` with radial lift to `#171A1F` behind the module |
| Chassis (module face) | `#1B1E23` |
| Chassis edge highlight | `#2C3138` (1 px top/left) |
| Recess (wells, LCD, meter tracks) | `#0C0E11` |
| Silkscreen (labels) | `#7D8590` |
| Ink (primary text) | `#E6E9ED` |
| Signal mint (live, clean, ON) | `#4BE3B0` |
| Amber (bypass, warnings, setup) | `#F2B544` |
| Clip red | `#FF5D5D` |
| Unlit LED | `#22262C` |

## Type

- egui default proportional face for UI text; monospace face for the LCD
  readout and numeric values.
- Silkscreen labels: 10.5 pt, uppercase, +1.6 pt letter spacing.
- Values: 13-14 pt. Power state: 15 pt bold uppercase.

## Components

- **Power button**: 150 pt circle in a recessed well. Outer ring = output level
  arc (mint) over an unlit track. Center cap shows a power glyph and
  ON / STANDBY. Lit state adds a soft mint glow.
- **Meter ladder**: vertical, 24 segments, mint to amber (-12 dB) to red (-3 dB),
  unlit segments visible. Peak hold tick.
- **Reduction knob**: 96 pt rotary, 270 degree sweep, mint value arc, pointer
  line, numeric value under it. Drag vertically, scroll, double-click = Max.
- **Rocker switch**: pill track, sliding cap, label to the right. On = mint (or
  amber for bypass, since bypass means "not cleaning").
- **Selector**: recessed well with value text and chevron (egui ComboBox,
  restyled).
- **LCD readout**: recessed monospace strip, mint text, shows DSP load, delay,
  sample rate, or the current error in red.
- **Patch note**: amber-outlined plate shown when no virtual cable exists, with
  the VB-CABLE link and the exact name to pick in the call app.

## Layout (760 x 600 canvas)

1. Header strip: wordmark left, channel tag, status LED + state right,
   language switch.
2. Strip: IN ladder | power button | reduction knob | OUT ladder.
3. Routing: SOURCE selector, ROUTE TO selector, refresh.
4. Footer: bypass rocker, start-with-OS rocker, LCD readout.

## Motion

Meters: fast attack, 0.85 per frame release, peak hold 1 s. Power glow eases
in over ~200 ms. No other animation.
