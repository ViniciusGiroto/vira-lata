<img src="crates/app/viralata.svg" alt="A caramel-coloured dog wearing headphones" width="128" align="right">

# Vira-lata

*A home for hardware nobody ported to Linux.* A **vira-lata** is a Brazilian street
mutt: no pedigree, adopted, and better for it. The one in the icon is a *caramelo*.

One window to configure peripherals whose makers only ship Windows software.
Unofficial: not made or endorsed by any of them.

> [!WARNING]
> **This project is vibe coded.** The code was written by an AI, and the protocols were
> worked out from the vendors' Windows programs, not from documentation. It writes
> settings to your devices, and not everything has been tried on real hardware.
>
> **Use it with caution and at your own risk.** I take no responsibility for any damage
> to your devices, your computer or your data.

| Folder | What it is |
|---|---|
| [`crates/app/`](crates/app) | `viralata`, the window, written with gpui |
| [`crates/redragon/`](crates/redragon/README.md) | `redragon`, library and command line for Redragon keyboards |
| [`crates/fortrek/`](crates/fortrek/README.md) | `fortrek`, library and command line for the Fortrek M5 Pro mouse |
| [`crates/common/`](crates/common) | What the drivers share: device access, configuration files, colours |

Supported so far: the Redragon Anivia K614-RGB keyboard and the Fortrek M5 Pro mouse.
[Others can be added](docs/ADDING-A-PERIPHERAL.md).

## Install

```sh
cargo install --path crates/app
cargo install --path crates/redragon   # optional: the command lines
cargo install --path crates/fortrek
install -Dm644 crates/app/viralata.desktop ~/.local/share/applications/viralata.desktop
install -Dm644 crates/app/viralata.svg ~/.local/share/icons/hicolor/scalable/apps/viralata.svg
```

## Device access (udev)

By default only root can configure the devices. When that is the case, the window
shows a command that installs a udev rule to give your user access.

**Know what you are allowing before you run it.** A rule does not give access to Vira-lata
alone, but to every program running as the logged-in user:

| Rule | What any of your programs can then do |
|---|---|
| [Redragon](crates/redragon/README.md#device-access-udev) | Read **everything typed** on the keyboard, passwords included, and change its settings |
| [Fortrek](crates/fortrek/README.md#device-access-udev) | Make the mouse **type and click**, read its movement and buttons, and change its settings |

Install only the rules for devices you have. The README of each driver shows its rule
and how to remove it. Do not run the window as root to avoid the rule.

## Use

Pick a device at the top; what is below belongs to it. Edits are saved on the
computer as you make them, and reach the device when you press **Apply**.

```
viralata                   open the window
viralata udev-rule FAMILY  print the udev rule that grants access
viralata --version         print the version
```

## Develop

```sh
cargo run -p viralata
cargo test --workspace
cargo clippy --workspace --all-targets
```

The Windows installers studied for each device go in `crates/<device>/ref/`, which git
ignores.
