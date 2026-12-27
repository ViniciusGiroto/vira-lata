use gpui::{Context, Div, SharedString, prelude::*};
use redragon::{
    keycodes::{GROUPS, LIGHT, MEDIA, MOUSE, hid_name},
    model::Action,
    protocol::default_code,
};

use super::{KeyTab, Redragon};
use crate::ui::widgets::{button, column, heading, hint, options, row, warning};

impl Redragon {
    /// Assigns `action` to the selected key; `None` restores the factory function.
    fn assign(&mut self, action: Option<Action>, cx: &mut Context<Self>) {
        let Some(index) = self.selected_key else {
            return;
        };
        let keys = &mut self.profile_mut().keys;
        match action {
            Some(action) => keys.insert(index, action),
            None => keys.remove(&index),
        };
        self.changed(cx);
    }

    /// Grid with every key the keyboard can send.
    pub fn key_grid(
        &self,
        cx: &mut Context<Self>,
        pick: fn(&mut Redragon, u8, &mut Context<Redragon>),
    ) -> Div {
        column().children(GROUPS.iter().map(|(name, keys)| {
            column()
                .child(heading(*name))
                .child(row().gap_1().children(keys.iter().map(|(hid, label)| {
                    button(("hid", usize::from(*hid)), *label)
                        .on_click(cx.listener(move |this, _, _, cx| pick(this, *hid, cx)))
                })))
        }))
    }

    fn pick_key(&mut self, hid: u8, cx: &mut Context<Self>) {
        let mods = self.mods;
        let plain = mods == 0
            && self
                .selected_key
                .and_then(|i| self.board.keys.get(i))
                .is_some_and(|key| key.hid == hid && default_code(key) != 0);
        self.assign((!plain).then_some(Action::Key { mods, hid }), cx);
    }

    /// Choices that give the selected key a function.
    fn actions<L: Into<SharedString>>(
        &self,
        id: &'static str,
        actions: impl Iterator<Item = (L, Action)>,
        cx: &Context<Self>,
    ) -> Div {
        let current = self.selected_key.and_then(|i| self.profile().keys.get(&i));
        options(
            id,
            actions,
            |action| current == Some(action),
            cx,
            |this, action, cx| this.assign(Some(action), cx),
        )
    }

    pub fn render_keys(&self, cx: &mut Context<Self>) -> Div {
        let key = self.selected_key.and_then(|i| self.board.keys.get(i));
        let Some(key) = key else {
            return hint("Select a key above to change what it does.");
        };
        let current = self.profile().keys.get(&key.index);
        let summary = current.map_or("Factory function".into(), |a| self.key_label(a));

        let header =
            row()
                .child(format!("{}:", key.label))
                .child(warning(summary))
                .child(
                    button("factory", "Factory function")
                        .on_click(cx.listener(|this, _, _, cx| this.assign(None, cx))),
                )
                .child(button("disable", "Disable key").on_click(
                    cx.listener(|this, _, _, cx| this.assign(Some(Action::Disabled), cx)),
                ));

        let tabs = [
            ("Key or shortcut", KeyTab::Key),
            ("Media and apps", KeyTab::Media),
            ("Macro", KeyTab::Macro),
            ("Mouse and lighting", KeyTab::Extra),
        ];
        let tabs = options(
            "keytab",
            tabs,
            |tab| *tab == self.key_tab,
            cx,
            |this, tab, cx| {
                this.key_tab = tab;
                cx.notify();
            },
        );

        let body = match self.key_tab {
            KeyTab::Key => column()
                .child(heading("Hold these modifiers"))
                .child(options(
                    "mod",
                    (0..8u8).map(|bit| (hid_name(0xE0 + bit), bit)),
                    |bit| self.mods >> bit & 1 == 1,
                    cx,
                    |this, bit, cx| {
                        this.mods ^= 1 << bit;
                        cx.notify();
                    },
                ))
                .child(self.key_grid(cx, Self::pick_key)),
            KeyTab::Media => {
                let media = MEDIA.iter();
                self.actions(
                    "media",
                    media.map(|(id, name)| (*name, Action::Media(*id))),
                    cx,
                )
            }
            KeyTab::Macro if self.settings().macros.is_empty() => {
                hint("There are no macros yet. Create one in the Macros tab.")
            }
            KeyTab::Macro => {
                let macros = self.settings().macros.iter();
                let actions = macros.map(|m| (m.name.clone(), Action::Macro(m.id)));
                self.actions("macro", actions, cx)
            }
            KeyTab::Extra => {
                let mouse = MOUSE.iter().map(|(id, name)| (*name, Action::Mouse(*id)));
                let light = LIGHT.iter().map(|(id, name)| (*name, Action::Light(*id)));
                column()
                    .child(hint(
                        "The Windows program knows these functions but hides them for the K614, \
                         so the keyboard may ignore them.",
                    ))
                    .child(heading("Mouse"))
                    .child(self.actions("mouse", mouse, cx))
                    .child(heading("Lighting"))
                    .child(self.actions("light", light, cx))
            }
        };
        column().gap_4().child(header).child(tabs).child(body)
    }
}
