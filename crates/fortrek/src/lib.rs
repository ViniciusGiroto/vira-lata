//! Configures the Fortrek M5 Pro mouse. The `fortrek` command and the Vira-lata
//! window are both built on this. The protocol is described in `docs/PROTOCOL.md`.

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::panic_in_result_fn,
        reason = "a failing test is supposed to panic"
    )
)]

pub mod device;
pub mod engine;
pub mod keys;
pub mod model;
pub mod protocol;
pub mod service;
pub mod store;

pub const NAME: &str = "Fortrek M5 Pro";

/// Gives the logged-in user access to the mouse.
pub const UDEV_RULE: &str = include_str!("../udev/70-fortrek.rules");
