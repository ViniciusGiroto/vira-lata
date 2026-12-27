//! Finding the mouse and writing to it. It cannot be asked for its settings.

use std::{path::PathBuf, thread::sleep, time::Duration};

use anyhow::{Context, Result, bail};
pub use common::hidraw::Presence;
use common::hidraw::{self, HidRaw, Transport};

use crate::protocol::{PID, REPORT_BUTTON, REPORT_COMMAND, Report, VID};

const RETRY_DELAY: Duration = Duration::from_millis(100);
/// The vendor program does not wait, but this is a slow USB 1.1 device.
const WRITE_DELAY: Duration = Duration::from_millis(5);

/// The node of the interface that takes commands. Other mice share the USB id, so
/// its report descriptor has to look right too.
pub fn find() -> Option<PathBuf> {
    let mut nodes = hidraw::nodes().into_iter();
    let node = nodes.find(|n| n.is(VID, PID) && takes_commands(&n.descriptor))?;
    Some(node.path)
}

fn takes_commands(descriptor: &[u8]) -> bool {
    let has = |items: &[u8]| descriptor.windows(items.len()).any(|w| w == items);
    // Report ids, and a feature item with seven 8-bit fields.
    has(&[0x85, REPORT_BUTTON]) && has(&[0x85, REPORT_COMMAND]) && has(&[0x95, 7, 0x75, 8, 0xB1, 2])
}

pub fn presence() -> Presence {
    match find().map(|path| hidraw::open(&path)) {
        Some(Ok(_)) => Presence::Ready,
        Some(Err(e)) if hidraw::denied(&e) => Presence::NoPermission,
        _ => Presence::Missing,
    }
}

pub fn open() -> Result<HidRaw> {
    let Some(path) = find() else {
        bail!("the mouse is not connected");
    };
    match hidraw::open(&path) {
        Err(e) if hidraw::denied(&e) => bail!(
            "no permission to open {}; install the rule printed by `fortrek udev-rule`",
            path.display()
        ),
        opened => opened.with_context(|| format!("cannot open {}", path.display())),
    }
}

pub fn send(io: &impl Transport, reports: &[Report]) -> Result<()> {
    for report in reports {
        hidraw::send(io, report, RETRY_DELAY)
            .with_context(|| format!("command {:02x} failed", report[1]))?;
        sleep(WRITE_DELAY);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Second interface of a real M5 Pro.
    #[rustfmt::skip]
    const DESCRIPTOR: &[u8] = &[
        0x05, 0x01, 0x09, 0x06, 0xa1, 0x01, 0x85, 0x03, 0x05, 0x07, 0x19, 0xe0, 0x29, 0xe7, 0x15,
        0x00, 0x25, 0x01, 0x95, 0x08, 0x75, 0x01, 0x81, 0x02, 0x95, 0x06, 0x75, 0x08, 0x15, 0x00,
        0x26, 0xff, 0x00, 0x05, 0x07, 0x19, 0x00, 0x29, 0xe7, 0x81, 0x00, 0xc0, 0x05, 0x0c, 0x09,
        0x01, 0xa1, 0x01, 0x85, 0x02, 0x19, 0x00, 0x2a, 0x9c, 0x02, 0x15, 0x00, 0x26, 0x9c, 0x02,
        0x95, 0x01, 0x75, 0x10, 0x81, 0x00, 0xc0, 0x06, 0x00, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85,
        0x06, 0x15, 0x00, 0x26, 0xff, 0x00, 0x09, 0x2f, 0x95, 0x02, 0x75, 0x08, 0x81, 0x02, 0xc0,
        0x06, 0x01, 0xff, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x07, 0x15, 0x00, 0x26, 0xff, 0x00, 0x09,
        0x20, 0x95, 0x07, 0x75, 0x08, 0xb1, 0x02, 0xc0, 0x05, 0x01, 0x09, 0x80, 0xa1, 0x01, 0x85,
        0x08, 0x19, 0x81, 0x29, 0x83, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x03, 0x81, 0x02,
        0x95, 0x05, 0x81, 0x01, 0xc0,
    ];

    #[test]
    fn recognises_the_command_interface() {
        assert!(takes_commands(DESCRIPTOR));
        assert!(!takes_commands(&DESCRIPTOR[..60]));
    }
}
