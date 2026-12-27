use gpui::{Context, Div, div, prelude::*};
use redragon::{
    animation::{ANIMATIONS, Settings},
    model::{MAX_BRIGHTNESS, SPEED_LEVELS},
    music::Player,
};

use super::Redragon;
use crate::ui::widgets::{column, heading, levels, options};

impl Redragon {
    /// Changes the animation settings; a running animation follows at once.
    pub fn edit_animation(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings_mut().animation);
        if let Some(player) = &self.music {
            player.set_animation(self.settings().animation.clone());
        }
        self.save_soon(cx);
        cx.notify();
    }

    fn start_animation(&mut self, cx: &mut Context<Self>) {
        self.music = Some(Player::animation(
            self.board,
            self.settings().animation.clone(),
        ));
        self.start_live_updates(cx);
        cx.notify();
    }

    pub fn render_animation(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.settings().animation;
        let running = self.music.as_ref().is_some_and(Player::is_animation);
        let count = self.board.keys.len();
        let about = format!("Drawn by the computer for these {count} keys");
        self.render_player(running, about, cx, Self::start_animation)
            .child(
                column().child(heading("Animation")).child(options(
                    "animation",
                    ANIMATIONS
                        .iter()
                        .map(|(animation, name)| (*name, *animation)),
                    |animation| *animation == settings.animation,
                    cx,
                    |this, animation, cx| this.edit_animation(cx, |s| s.animation = animation),
                )),
            )
            .child(
                div()
                    .flex()
                    .gap_8()
                    .child(levels(
                        "Speed",
                        1..=SPEED_LEVELS,
                        settings.speed,
                        cx,
                        |this, v, cx| this.edit_animation(cx, |s| s.speed = v),
                    ))
                    .child(levels(
                        "Brightness",
                        1..=MAX_BRIGHTNESS,
                        settings.brightness,
                        cx,
                        |this, v, cx| this.edit_animation(cx, |s| s.brightness = v),
                    )),
            )
            .child(self.render_color_choice(settings.color, cx, |this, cx| {
                this.edit_animation(cx, |s| s.color = None);
            }))
    }
}
