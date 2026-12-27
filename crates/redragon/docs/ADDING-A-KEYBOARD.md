# Adding a keyboard

This works for keyboards that speak the protocol in [PROTOCOL.md](PROTOCOL.md).
Many Redragon models with a Sinowealth controller probably do, but only the
K614-RGB has been tried. The rest of the program needs no changes.

## 1. Get the data

Install or unpack the Windows program of that model and open its `Cfg.ini`
(UTF-8 or UTF-16 text). If there is no such file, or `VID`, `PSD` and `K1` are
missing from it, the model most likely uses other software and another protocol.

| `Cfg.ini` | Board field |
|---|---|
| `VID`, `PID` | `vid`, `pid` |
| `PSD` | `signature`: six bytes in hexadecimal (`46,52,38,35,34,36` is `FR8546`) |
| `rcKB` | `width`, `height`: its last two numbers |
| `K1`, `K2`, … | `keys`: x1, y1, x2, y2 first; matrix slot and LED slot last |
| `UnRectKey` | `enter_step`, if Enter is not a rectangle |
| `LedOpt1`, … | `effects`: the 1st number is the firmware's; the 3rd, 4th and 6th tell whether speed, brightness and colour can be set. Names are up to you |
| `GaoshouKey1..5` | `default_layouts`, as decimal or hexadecimal HID usages |

Labels and the HID usage of each key have to be filled in by hand, from what is
printed on the keyboard.

## 2. Add the board

1. Copy `src/boards/k614.rs`, fill it in, and give it a new `id`. The id goes in
   users' configuration files, so it can never change afterwards.
2. In `src/boards/mod.rs`, add the `mod` line and list the board in `BOARDS`.
3. If the USB id is new, add a line for it to `udev/70-redragon.rules`, and
   install the file again.
4. Run `cargo test`. It checks the board for duplicate slots, keys outside the
   drawing, effects in the wrong order and a missing udev line.

The order of `keys` and `effects` is also permanent: saved settings refer to them
by position.

## 3. Try it on the keyboard

1. `redragon list` should say it is connected. If not, `redragon probe --keyboard ID`
   gives the reason, including the signature the keyboard answered with.
2. `redragon probe --keyboard ID` only reads. The effect, speed and brightness should
   match what the keyboard is doing, and an unmodified keyboard should have 0 keys
   with a non-factory function. Many such keys mean that matrix slots or HID usages
   are wrong: stop here, because applying a profile would write them.
3. `redragon backup --keyboard ID`, then `redragon calibrate --keyboard ID`, which goes
   through every key and colour and puts the settings back at the end.

Nothing is ever written to a keyboard whose signature does not match, since many
different keyboards share the USB id `258a:0049`.

## Other protocols

A model with another protocol needs its own version of `Keyboard` in
`src/device.rs` (`read`, `apply`, `restore`, `stream`), chosen by a new field in
`Board`. The profiles, macros, configuration file and window can stay as they are.
