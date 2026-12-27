//! What the drivers share, so that a new one only has to describe its own device.

#![cfg_attr(
    test,
    allow(
        clippy::disallowed_macros,
        clippy::disallowed_methods,
        clippy::panic_in_result_fn,
        reason = "a failing test is supposed to panic"
    )
)]

pub mod bytes;
pub mod color;
pub mod files;
pub mod hidraw;
pub mod non_empty;
