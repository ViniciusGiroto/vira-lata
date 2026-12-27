//! Configures Redragon keyboards. The `redragon` command and the Vira-lata
//! window are both built on this.

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::panic_in_result_fn,
        reason = "a failing test is supposed to panic"
    )
)]

pub mod animation;
pub mod boards;
pub mod device;
pub mod keycodes;
pub mod mck;
pub mod model;
pub mod music;
pub mod protocol;
pub mod recorder;
mod snake;
pub mod store;

/// Gives the logged-in user access to every supported keyboard.
pub const UDEV_RULE: &str = include_str!("../udev/70-redragon.rules");
