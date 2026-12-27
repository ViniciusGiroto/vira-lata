# Adding a peripheral

For another Redragon keyboard, see
[crates/redragon/docs/ADDING-A-KEYBOARD.md](../crates/redragon/docs/ADDING-A-KEYBOARD.md) instead;
the window picks it up by itself. This page is for a new family; `crates/fortrek/`
is a small example to follow.

## 1. The library

Make a crate in `crates/`, say `crates/acme/`; the workspace picks it up by itself.
It holds the protocol, the settings files, a `UDEV_RULE`, and a
command line if one is useful. It must not depend on gpui.

Use the `common` crate for what every driver needs:

| Module | What it has |
|---|---|
| `hidraw` | Finding interfaces, opening them, feature reports with retries, `Presence` |
| `files` | Configuration and data folders, loading, writing in one step |
| `color` | RGB, HSV and hex |
| `bytes` | `put` and `get` for parts of a report, with errors when they do not fit |
| `non_empty` | A list that always has an item, for profiles |

### Rules for the code

Run `cargo +nightly fmt` before every commit. Grouping the imports by crate needs the
nightly formatter; plain `cargo fmt` warns and leaves them alone.
`cargo clippy --workspace --all-targets` has to pass. A new crate opts in with
`[lints] workspace = true`, and starts with the same `cfg_attr(test, …)` as the others.

- **Nothing panics.** No `unwrap`, `expect`, `panic!`, `assert!`, `x[i]`, `Vec::remove` and
  so on, except in tests. Use `get`, and return an error for what is missing.
- **Never skip a bad value on its way to a device.** Return an error before writing.
- **No unsafe code** when a safe crate does the same, such as `rustix`. Otherwise add
  `#[expect(unsafe_code, reason = "…")]` and a `SAFETY` comment. The app forbids it.

## 2. The view

1. Add the crate to `crates/app/Cargo.toml`.
2. Create `crates/app/src/peripherals/acme/mod.rs` with a gpui view. It gets all the
   space below the device bar and can look however the device needs.
3. Implement `Peripheral` for the `Entity` of that view, and export a `FAMILY`. The
   end of `crates/app/src/peripherals/fortrek/mod.rs` is an example.
4. In `crates/app/src/peripherals/mod.rs`, add the `mod` line and list it in `FAMILIES`.

The window needs no other change: the device bar, choosing what to open on, the
`udev-rule` command and saving on exit all go through `FAMILIES`.

The parts to build the view from are in `crates/app/src/ui/`. None of them knows a device:

| Part | What it is |
|---|---|
| `page::page` | The whole layout: sidebar, tabs, scrolling panel and footer |
| `page::sidebar` | Profile list with New, Duplicate, Reset and Delete; implement `Profiles` |
| `page::footer` | Connection, status message and the Apply button |
| `page::watch_devices`, `page::save_soon` | Looking for devices, and saving after a pause in typing |
| `color_picker::ColorPicker` | Presets, hue, saturation and value sliders, and a hex field. Emits `Picked` |
| `keyboard::keyboard` | A keyboard drawn from key positions, with clicking and dragging |
| `widgets::options`, `widgets::levels` | A row of choices: tabs, modes, speeds |
| `widgets` (others) | `button`, `primary`, `enabled`, `slider`, `swatch`, `dot`, `heading`, `hint`, `warning` |
| `input::TextInput` | A text field. Emits `Changed` |

If a second device needs something that is still inside another one's folder, move it
to `crates/app/src/ui/` instead of copying it.

Things to know:

- The view looks for its own devices, off the UI thread, and calls `cx.notify()`
  when that changes. The window then asks for `devices` again.
- All views exist from the start, also those not on screen. Stop in `hidden` whatever
  should not go on in the background.
- A view with sliders of its own keeps a `Drag` and passes it to each `slider`.
- `permission_help` explains how to get access when it is missing.
