//! The peripherals this program can configure.
//!
//! Each family of devices is a module with its own view and talks to its own
//! library. To add one, implement `Peripheral` and list it in `FAMILIES`; see
//! `docs/ADDING-A-PERIPHERAL.md`.

mod fortrek;
mod redragon;

use gpui::{
    AnyView, App, ClickEvent, ClipboardItem, Context, Div, Subscription, Window, div, prelude::*,
    px, rgb,
};

use crate::{
    shell::Shell,
    ui::{
        theme,
        widgets::{button, column, row},
    },
};

pub const FAMILIES: &[Family] = &[redragon::FAMILY, fortrek::FAMILY];

pub struct Family {
    /// Used on the command line and in the name of the udev file.
    pub id: &'static str,
    pub udev_rule: &'static str,
    pub open: fn(&mut App) -> Box<dyn Peripheral>,
}

/// An entry in the device bar.
pub struct Device {
    /// Unique within its family.
    pub id: &'static str,
    pub name: &'static str,
    pub connected: bool,
    /// Whether the family's view is showing this one.
    pub selected: bool,
}

/// What the window needs from a family, usually implemented for the `Entity` of
/// its view.
pub trait Peripheral {
    /// Models worth showing: plugged in, or with saved settings.
    fn devices(&self, cx: &App) -> Vec<Device>;
    fn select(&self, id: &str, cx: &mut App);
    /// Everything below the device bar.
    fn view(&self) -> AnyView;
    /// Calls `Shell::peripheral_changed` whenever `devices` may have changed.
    fn watch(&self, cx: &mut Context<Shell>) -> Subscription;
    /// Another family is now on screen.
    fn hidden(&self, cx: &mut App);
    /// The window is closing: write anything not saved yet.
    fn flush(&self, cx: &mut App);
}

pub fn find(id: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|f| f.id == id)
}

/// Shell command that gives the user access to a family's devices.
fn udev_command(family: &Family) -> String {
    let exe =
        std::env::current_exe().map_or_else(|_| "viralata".into(), |p| p.display().to_string());
    udev_command_for(&exe, family)
}

fn udev_command_for(exe: &str, family: &Family) -> String {
    let exe = exe.replace('\'', r"'\''");
    let id = family.id;
    format!(
        "'{exe}' udev-rule {id} | sudo tee /etc/udev/rules.d/70-{id}.rules && \
         sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=hidraw"
    )
}

/// Explains how to grant access to a family's devices, with a button to copy the
/// command that does it.
pub fn permission_help(
    family: &Family,
    copied: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let command = udev_command(family);
    column()
        .p_3()
        .rounded_md()
        .border_1()
        .border_color(rgb(theme::WARN))
        .child(
            "The device is connected, but only root may configure it. \
             Run this once in a terminal to give your user access:",
        )
        .child(
            div()
                .p_2()
                .rounded_md()
                .bg(rgb(theme::BG))
                .text_size(px(12.))
                .child(command.clone()),
        )
        .child(row().child(
            button("copy", "Copy command").on_click(move |event, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                copied(event, window, cx);
            }),
        ))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn families_are_consistent() {
        let ids: HashSet<_> = FAMILIES.iter().map(|f| f.id).collect();
        assert_eq!(ids.len(), FAMILIES.len(), "duplicate id");
        for family in FAMILIES {
            assert!(family.udev_rule.contains("uaccess"), "{}", family.id);
            assert!(udev_command(family).contains(family.id));
        }
        let command = udev_command_for("/a b/it's", &FAMILIES[0]);
        assert!(command.starts_with(r"'/a b/it'\''s' udev-rule "));
    }
}
