# Protocol of the Fortrek M5 Pro

Read from the code of `gaming_mouse.exe`, the Windows program (the installer is an
InstallShield package around an MSI). Addresses are from that file. **No command here has
been tried on a real mouse yet.** The USB ids, the report descriptors and "Reading" below
come from one.

## Device

USB id `18f8:0fc0`, "USB GAMING MOUSE", low speed. Other mice share this id. The
second interface has the keyboard and these vendor reports:

| Report | Kind | Length | Use |
|---|---|---|---|
| 6 | input | 2 | a button without a function of its own, or a new DPI stage |
| 7 | feature | 7 | commands |

The Windows program only ever writes report 7.

## Reading

The mouse does answer a read of report 7, with up to 32 bytes of its working state:

`07 00 80 04 1c 0c 02 18 11 LL 20 TT TT SS 00 …`

- `LL` goes from 0 to 6 and round again, a step every 5.2 s, when the mouse is left on its
  cyclic light: most likely the current colour. While the DPI button was being pressed it
  stepped irregularly and jumped, so a press seems to change it too.
- `TT TT` is 4000 (little endian) and briefly a little less: a countdown.
- `SS` is 0, 2 or 4. Unknown.
- Nothing else changed, also not while the DPI button was pressed. Whether the fixed bytes
  depend on the settings is unknown; there are too few to hold all of them.

Every other report id is empty, zero, or filled with its own number. So no settings have
been found that could be read back. Reads after a command have not been tried.

## Commands

Bytes after the report id; the rest is zero. "Apply" (`0x408810`) sends the first six
kinds in this order: buttons, wheel, light, then DPI and colour for each stage, fire.

| Bytes | Meaning |
|---|---|
| `10 button function` | Function of a button |
| `11 wheel 00` | 0 scrolls, 1 changes the volume |
| `13 colours mode` | Light |
| `09 40+stage dpi enabled` | One DPI stage. The first byte is the stage to use now (from 0), the last one a bit per enabled stage |
| `14 stage<<5+green red<<4+blue` | Colour of a stage. Four bits each and inverted: 0 is brightest, 15 is off |
| `12 high low` | Pause between Fire clicks, in units of 8 ms |
| `15 k1 … k6` | Hold these keys (HID usages, modifiers as `E0`…`E7`) |
| `16 xx buttons` | Hold mouse buttons; a bit is **clear** while held: 0 left, 1 right, 2 middle. The Windows program leaves the byte before it unset |
| `17 high low` | Press a consumer control usage. It is never released |
| `20` | Sent when the program closes, or cannot find its settings. Effect unknown; not used here |

**Buttons:** 1 left, 2 wheel, 3 right, 5 side front, 4 side back, 8 behind the wheel.

**Functions:** 0 none (see below), 1 left, 2 middle, 3 right, 4 back, 5 forward, 6 next
DPI, 7 show desktop, 8 double click, 9 fire, 10 off, 11 DPI up, 12 DPI down.

**DPI byte:** `code<<4 + 8 + stage`. Codes for 200, 400, 600, 800, 1000, 1200, 1600,
2000, 2400, 3200, 4000 and 4800 are 1, 2, 3, 4, 5, 6, 7, 9, 11, 13, 14 and 15. The last
two are uncertain: the picture behind the settings says 4000 and 4800, but a label drawn
by the program says 4800 and 5200.

**Light mode:** `80+t` fixed, `90+t` cyclic, `86` static, `87` off, where `t` is 6 minus
the seconds (1 to 6). The colour bits, from bit 0, are yellow, blue, magenta, green, red,
cyan and white. The names are those of the program; what sets "fixed" apart from "static"
has to be seen on the mouse.

## Buttons handled by the computer

With function 0, the mouse sends `06 F0+button state`, where a state of `80` is the
release and anything else the press. The program answers with `15`, `16` and `17`, and the
mouse then types or clicks as if by itself. That is how shortcuts, media keys and macros
work, and why they need a program running. With the DPI functions, the same report has the
new stage in place of the state.

## Settings that never reach the mouse

- **Report rate:** present in the settings file and the skin, but no command carries it.
- **Pointer precision and wheel speed:** the program changes the Windows settings.
