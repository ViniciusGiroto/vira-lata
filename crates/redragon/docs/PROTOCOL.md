# K614-RGB protocol

Derived by static analysis of `KeyboardDrv.exe` (build 20231019) and its `Cfg.ini`.
Implemented in `src/protocol.rs` (encoding) and `src/device.rs` (transport).

The keyboard is a Sinowealth controller, USB `258a:0049`. Interface 0 is a boot
keyboard. Interface 1 carries the vendor feature reports 5, 6 and 8.

## Transactions

| Operation | Report | Bytes |
|---|---|---|
| Select a block to read | Set feature 5, 6 bytes | `05 cmd\|80 addr 00 00 00` |
| Read it, 20 ms later | Get feature 6, 1032 bytes | `06 cmd\|80 …`, data from offset 8 |
| Write a block | Set feature 6, 1032 bytes | `06 cmd addr 00 40 00 00 00`, data from offset 8 |
| Ask for the model | Set feature 5, 6 bytes | `05 81 00 00 00 00` |
| Read it, 20 ms later | Get feature 5, 8 bytes | `05 01`, then the signature |
| Music frame | Set feature 8, 382 bytes | `08 0A 7A 01`, then 126 × R G B |

The profile write has `00` instead of `40` at offset 4. Writes are retried three
times, 200 ms apart, with 50 ms between blocks.

| Block | cmd | Address | Read by the Windows program |
|---|---|---|---|
| Profile (136 bytes) | 03 | B6 | yes |
| Key matrix (1024) | 04 | D4 | yes |
| Macros (4 × 1024) | 05 | DC E0 E4 E8 | no |
| Effect colours | 08 | B8 | no |
| Custom layouts (2 × 1024) | 09 | BC C0 | no |

Write order: effect colours, custom layouts, macros, key matrix, profile.

The signature is `PSD` in `Cfg.ini`, in hexadecimal: `46 52 38 35 34 36`, or `FR8546`,
for the K614-RGB. A real one answers exactly that. Keyboards of other brands and
models share its USB id, so the signature is what identifies the model.

## Profile

| Offset | Meaning |
|---|---|
| 0 | 0 |
| 12 | 1 in custom mode |
| 13 | effect: 0 off, 1–20 built in, 21 custom |
| 14 | `20` + custom layout (0–4) |
| 28, 29 | `FF FF` |
| 30 + 2i | effect i+1: colour slot 0–6, or 7 for multicolour |
| 31 + 2i | effect i+1: speed (1–4) << 4 \| brightness (0–4) |
| 70, 71 | `5A A5`, stamped by the Windows program; absent on a factory keyboard |

Everything else is written back as it was read.

## Colours

- **Effect colours:** 21 zero bytes, then 7 × R G B for each effect.
- **Custom layouts:** five layouts of 378 bytes, each three planes of 126 bytes in
  the order blue, green, red, indexed by LED number.
- **Music frames** are indexed by matrix number instead.

`src/layout.rs` has both numbers for every key.

## Key matrix

132 little-endian 32-bit entries, indexed by `column * 6 + row`. Tables for Fn
follow at `210` and `2D0` (48 entries each). An entry whose first byte is 2 points
to the entry of the `210` table given by its last byte.

| Function | Bytes |
|---|---|
| Disabled | `00 00 00 00` |
| Key, with optional modifiers | `00 00 modifiers usage` |
| Modifier alone | `06 00 00 E0–E7` |
| Consumer control | `04 00 usage-high usage-low` |
| Macro | `10 00 repeat slot`; repeat 1 count, 2 until any key, 4 until release |
| Mouse button | `F0–F4 00 00 07` |
| Lighting control | see `LIGHT` in `src/keycodes.rs` |

The Windows program hides the last two on the K614.

## Macros

32 slots of 128 bytes. A slot starts with the repeat count, big endian, followed by
events of two bytes: `release << 7 | pause` and the HID usage. The pause is 3–127 ms.
A longer pause puts its remainder below 100 ms in the event and adds
`00 03 high low`, a count of 100 ms. Mouse buttons are `F0`–`F2`.

## `.mck` files

834 bytes, each rotated right by two bits. Little endian:

| Offset | Meaning |
|---|---|
| 0 | `FAFB88A0` |
| 4 | id |
| 10 | repeat: 0 count, 1 until any key, 2 until release |
| 14 | name, 40 UTF-16 units |
| 68 | repeat count (16 bits) |
| 6A | events: key (16 bits, Windows VK), pressed (16), pause in ms (32); key 0 ends |

Offsets in this table and in the key matrix section are hexadecimal.
