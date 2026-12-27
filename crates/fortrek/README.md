# Fortrek for Linux

Library and command line to configure the Fortrek M5 Pro mouse on Linux. The window is
part of [Vira-lata](../../README.md). Unofficial: not made or endorsed by Fortrek. The
protocol was reverse engineered from the Windows program; see
[docs/PROTOCOL.md](docs/PROTOCOL.md).

> [!WARNING]
> Vibe coded, and used at your own risk: see the [warning](../../README.md) of the project.

> **Not yet tried on a real mouse.** The commands are those the Windows program would
> send. No way to read its current settings is known, so they cannot be backed up first;
> `fortrek reset` and `fortrek apply` send the Windows program's defaults.

## What it does

- **Buttons:** clicks, back and forward, double click, fire, DPI, show desktop, off,
  shortcuts, media keys and macros.
- **DPI:** six stages from 200 to 4800, each with its colour.
- **Lighting:** fixed, cyclic, static and off.
- **Wheel:** scroll or volume.

Shortcuts, media keys and macros are carried out by the computer, so they only work while
Vira-lata is open or `fortrek run` is running. The rest is done by the mouse.

Report rate is not offered: the Windows program shows it but never sends it.

## Install

```sh
cargo install --path crates/fortrek   # from the root of the repository
```

## Device access (udev)

By default only root can configure the mouse. A udev rule gives your user access.

> [!CAUTION]
> **The rule lets every program you run make this mouse type keys and click**, as if you
> did it, and also read its movement and buttons and change its settings. It cannot be
> limited to this program. Do not install it if you run software you do not trust.

It covers every device with the USB id `18f8:0fc0`, which other mice share. Look at it
first, then install it:

```sh
fortrek udev-rule
fortrek udev-rule | sudo tee /etc/udev/rules.d/70-fortrek.rules
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=hidraw
```

If the mouse still cannot be configured, unplug it and plug it in again. To undo it:

```sh
sudo rm /etc/udev/rules.d/70-fortrek.rules
sudo udevadm control --reload
```

and plug the mouse in again.

## Use

```sh
fortrek set button 4 key:ctrl+c
fortrek set dpi 1 1600 FF8000
fortrek set light static
fortrek macro greet "+shift h -shift i 50ms enter"
fortrek set button 5 macro:greet
fortrek run                      # or "apply", without shortcuts and macros
```

`apply` and `run` send the whole profile and replace what is on the mouse.

`fortrek help` lists everything. Settings are in `~/.config/fortrek/config.json`, shared
with the window. A file that cannot be read is renamed to `config.json.bad`.
