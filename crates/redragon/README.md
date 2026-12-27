# Redragon for Linux

Library and command line to configure Redragon keyboards on Linux. The window is
part of [Vira-lata](../../README.md). Unofficial: not made or endorsed by
Redragon. The only model supported so far is the
Anivia K614-RGB; [others can be added](docs/ADDING-A-KEYBOARD.md).
The protocol was reverse engineered from the Windows program; see
[docs/PROTOCOL.md](docs/PROTOCOL.md).

> [!WARNING]
> Vibe coded, and used at your own risk: see the [warning](../../README.md) of the project.

> **Checked on a real K614-RGB:** reading, saving and restoring settings, every key
> position, colour order, basic remapping and playing a macro. Not every effect,
> media key and macro repeat mode has been tried.

## What it does

- **Several keyboards:** each model has its own profiles, macros and animation. Pick
  one at the top of the window. Two keyboards of the same model share their settings, and
  only the first one found is configured.
- **Lighting:** the 20 built-in effects, custom and off, with speed, brightness,
  seven colours per effect, and five custom layouts painted key by key.
- **Animations:** snake, rain, ripples, wave and twinkle, drawn by the computer for
  the keys that exist, while the app or `redragon animate` is running. The K614's own effects assume a
  numeric keypad, so its Retro snake disappears for part of its path.
- **Keys:** remap any key except Fn to another key, a shortcut, a media or
  application key, or a macro, or disable it.
- **Macros:** record from the keyboard or build by hand, edit pauses, choose how it
  repeats, and import or export the Windows program's `.mck` files.
- **Profiles:** create, duplicate, rename, delete, import, export and reset. They
  live on the computer; the keyboard holds the one you applied last.
- **Music:** lights the keys to what the computer is playing. The effects are new,
  not copies of the Windows ones.

Not included: importing Windows profile files, changing Fn combinations, and
firmware updates.

## Install

```sh
cargo install --path crates/redragon   # from the root of the repository
```

The Music tab needs `parec` (Fedora: `pulseaudio-utils`).

## Device access (udev)

By default only root can configure the keyboard. A udev rule gives your user access.

> [!CAUTION]
> **The rule lets every program you run read what is typed on this keyboard**, passwords
> included, and change its settings, key assignments and macros. It cannot be limited to
> this program. Do not install it if you run software you do not trust.

It covers every device with the USB id `258a:0049`, which may include keyboards of other
makes. Look at it first, then install it:

```sh
redragon udev-rule
redragon udev-rule | sudo tee /etc/udev/rules.d/70-redragon.rules
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=hidraw
```

If the keyboard still cannot be configured, unplug it and plug it in again. To undo it:

```sh
sudo rm /etc/udev/rules.d/70-redragon.rules
sudo udevadm control --reload
```

and plug the keyboard in again.

## Use

Profiles are made in the Vira-lata window. The command line reads the same files,
so either works without the other running.

```
redragon list             show the supported keyboards
redragon probe            read the keyboard and print its settings (no writes)
redragon backup [FILE]    save lighting settings and key assignments
redragon restore [FILE]   write such a backup back to the keyboard
redragon apply [PROFILE]  write a saved profile
redragon animate          play the chosen animation without the window
redragon calibrate        check every key and colour with your help
redragon udev-rule        print the udev rule
redragon --version        print the version
```

Commands use the connected keyboard, preferring the one last shown in the window.
Add `--keyboard ID` to choose another.

Before the first write, the keyboard's settings are saved to
`~/.local/share/redragon/k614-rgb/original-settings.json`; `redragon restore` puts them back.
The backup has the effect settings and key assignments. It does **not** have effect
colours, custom layouts or the contents of macros, because the Windows program
never reads those and it is unknown whether the keyboard can return them.

Key labels follow the ABNT2 layout. The keyboard sends positions, so with another
system layout a key may type something different from its label.

## Files

- `~/.config/redragon/config.json`: profiles, macros and animation settings, grouped
  by keyboard id.
- `~/.local/share/redragon/<keyboard id>/`: the backup described above, and the result
  of the last calibration.

Backups and exported profiles name their keyboard and are refused by other models.

The format may change between versions, without support for older files. A file that
cannot be read is renamed to `config.json.bad` instead of being overwritten.

## Develop

Everything specific to a model is in `src/boards/`. The library has no interface
code; the views are in `../app/src/peripherals/redragon/`.

```sh
cargo test -p redragon
cargo clippy --all-targets
```
