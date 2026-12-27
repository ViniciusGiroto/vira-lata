//! The page of a device: profiles on the left, tabs beside them, and a footer with
//! the button that writes to the device.

use std::time::Duration;

use common::hidraw::Presence;
use gpui::{Context, Div, Entity, SharedString, Stateful, Task, div, prelude::*, px, rgb};

use super::{
    input::TextInput,
    theme,
    widgets::{button, choice, column, enabled, heading, hint, primary, row},
};

/// The message in the footer.
pub struct Status {
    pub text: SharedString,
    pub color: u32,
}

impl Status {
    pub fn info(text: impl Into<SharedString>) -> Self {
        Self::new(text, theme::DIM)
    }

    pub fn ok(text: impl Into<SharedString>) -> Self {
        Self::new(text, theme::OK)
    }

    pub fn error(error: &anyhow::Error) -> Self {
        Self::new(format!("{error:#}"), theme::WARN)
    }

    fn new(text: impl Into<SharedString>, color: u32) -> Self {
        let text = text.into();
        Self { text, color }
    }
}

/// A view that keeps profiles, for `sidebar`.
pub trait Profiles: Sized + 'static {
    fn profile_names(&self) -> Vec<String>;
    fn active_profile(&self) -> usize;
    /// Edits the name of the active profile.
    fn name_input(&self) -> &Entity<TextInput>;
    /// Set by the first click on Delete. Clear it when the profile changes.
    fn confirm_delete(&self) -> bool;
    fn set_confirm_delete(&mut self, confirm: bool);

    fn switch_profile(&mut self, index: usize, cx: &mut Context<Self>);
    /// Adds a profile with this name and the default settings.
    fn new_profile(&mut self, name: String, cx: &mut Context<Self>);
    fn duplicate_profile(&mut self, cx: &mut Context<Self>);
    fn reset_profile(&mut self, cx: &mut Context<Self>);
    fn delete_profile(&mut self, cx: &mut Context<Self>);

    /// More buttons for the active profile.
    fn profile_tools(&self, _: &Context<Self>) -> Option<Div> {
        None
    }
}

pub fn sidebar<V: Profiles>(view: &V, cx: &Context<V>) -> Stateful<Div> {
    let names = view.profile_names();
    let count = names.len();
    let profiles = names.into_iter().enumerate().map(|(i, name)| {
        let name = if name.is_empty() {
            "Unnamed".into()
        } else {
            name
        };
        choice(("profile", i), name, i == view.active_profile())
            .w_full()
            .truncate()
            .on_click(cx.listener(move |this, _, _, cx| this.switch_profile(i, cx)))
    });
    column()
        .id("sidebar")
        .flex_none()
        .w(px(200.))
        .h_full()
        .p_3()
        .overflow_y_scroll()
        .bg(rgb(theme::PANEL))
        .border_r_1()
        .border_color(rgb(theme::BORDER))
        .child(heading("Profiles"))
        .children(profiles)
        .child(
            row()
                .child(
                    button("new", "New").on_click(cx.listener(move |this, _, _, cx| {
                        this.new_profile(format!("Profile {}", count + 1), cx);
                    })),
                )
                .child(
                    button("duplicate", "Duplicate")
                        .on_click(cx.listener(|this, _, _, cx| this.duplicate_profile(cx))),
                ),
        )
        .child(div().pt_3().child(heading("Selected profile")))
        .child(view.name_input().clone())
        .children(view.profile_tools(cx))
        .child(
            button("reset", "Reset to defaults")
                .on_click(cx.listener(|this, _, _, cx| this.reset_profile(cx))),
        )
        .when(count > 1, |s| {
            let label = if view.confirm_delete() {
                "Click again to delete"
            } else {
                "Delete"
            };
            s.child(
                button("delete", label).on_click(cx.listener(|this, _, _, cx| {
                    if this.confirm_delete() {
                        this.delete_profile(cx);
                    } else {
                        this.set_confirm_delete(true);
                        cx.notify();
                    }
                })),
            )
        })
}

pub struct Footer<'a> {
    /// What the device is called in messages, such as "keyboard".
    pub device: &'static str,
    pub presence: Presence,
    pub busy: bool,
    pub status: &'a Status,
    /// Whether there are changes the device does not have.
    pub pending: bool,
}

pub fn footer<V: 'static>(
    state: Footer,
    cx: &Context<V>,
    apply: fn(&mut V, &mut Context<V>),
) -> Div {
    let device = state.device;
    let ready = state.presence == Presence::Ready && !state.busy;
    let mut letters = device.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    let name: String = first.chain(letters.clone()).collect();
    let (connection, tint) = match state.presence {
        Presence::Ready => (format!("{name} connected"), theme::OK),
        Presence::NoPermission => ("No permission".into(), theme::WARN),
        Presence::Missing => (format!("{name} not found"), theme::WARN),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_4()
        .px_4()
        .py_2()
        .border_t_1()
        .border_color(rgb(theme::BORDER))
        .child(div().text_color(rgb(tint)).child(connection))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(rgb(state.status.color))
                .child(state.status.text.clone()),
        )
        .when(state.pending && ready, |s| {
            s.child(hint(format!("Not on the {device} yet")))
        })
        .child(enabled(
            primary("apply", format!("Apply to {device}")),
            ready,
            cx,
            apply,
        ))
}

/// Puts the page together. `top` stays in place while `panel` scrolls.
pub fn page(
    sidebar: impl IntoElement,
    top: impl IntoIterator<Item = Div>,
    panel: Div,
    footer: Div,
) -> Div {
    let content = column()
        .flex_1()
        .min_w_0()
        .h_full()
        .gap_3()
        .p_4()
        .children(top)
        .child(
            div()
                .id("panel")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(panel.pb_4()),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(sidebar)
                .child(content),
        )
        .child(footer)
}

/// Runs `save` shortly. Dropping the task, as by asking again, cancels it, so that
/// typing does not write a file for every letter.
pub fn save_soon<V: 'static>(cx: &Context<V>, save: fn(&mut V, &mut Context<V>)) -> Task<()> {
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(400))
            .await;
        this.update(cx, save).ok();
    })
}

/// Looks for devices off the UI thread, now and every two seconds, for as long as the
/// view exists.
pub fn watch_devices<V: 'static, T: Send + 'static>(
    cx: &Context<V>,
    scan: fn() -> T,
    found: fn(&mut V, T, &mut Context<V>),
) {
    cx.spawn(async move |this, cx| {
        loop {
            let devices = cx.background_executor().spawn(async move { scan() }).await;
            if this
                .update(cx, |this, cx| found(this, devices, cx))
                .is_err()
            {
                return;
            }
            cx.background_executor().timer(Duration::from_secs(2)).await;
        }
    })
    .detach();
}
