//! HID feature reports over Linux hidraw nodes.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use rustix::{
    event::{PollFd, PollFlags, poll},
    io::Errno,
};

pub const RETRIES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Missing,
    NoPermission,
    Ready,
}

/// One interface of a plugged-in device.
pub struct Node {
    /// In `/dev`.
    pub path: PathBuf,
    /// HID device in sysfs, inside the USB interface, inside the USB device.
    pub device: PathBuf,
    pub descriptor: Vec<u8>,
    uevent: String,
}

impl Node {
    /// Whether it is a USB device with these ids.
    pub fn is(&self, vid: u16, pid: u16) -> bool {
        let id = format!("HID_ID=0003:{vid:08X}:{pid:08X}");
        self.uevent.lines().any(|l| l == id)
    }

    pub fn has_report(&self, id: u8) -> bool {
        self.descriptor.windows(2).any(|w| w == [0x85, id])
    }
}

/// Every HID interface there is, sorted by path.
pub fn nodes() -> Vec<Node> {
    let Ok(entries) = fs::read_dir("/sys/class/hidraw") else {
        return Vec::new();
    };
    let mut nodes: Vec<Node> = entries
        .flatten()
        .filter_map(|entry| {
            let device = entry.path().join("device").canonicalize().ok()?;
            Some(Node {
                path: Path::new("/dev").join(entry.file_name()),
                descriptor: fs::read(device.join("report_descriptor")).unwrap_or_default(),
                uevent: fs::read_to_string(device.join("uevent")).unwrap_or_default(),
                device,
            })
        })
        .collect();
    nodes.sort_by(|a, b| a.path.cmp(&b.path));
    nodes
}

pub fn open(path: &Path) -> io::Result<HidRaw> {
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    Ok(HidRaw(file))
}

pub fn denied(error: &io::Error) -> bool {
    error.kind() == ErrorKind::PermissionDenied
}

/// Sends a feature report, trying again when the device refuses it.
pub fn send(io: &impl Transport, report: &[u8], retry_delay: Duration) -> io::Result<()> {
    for _ in 1..RETRIES {
        if io.set_feature(report).is_ok() {
            return Ok(());
        }
        sleep(retry_delay);
    }
    io.set_feature(report)
}

/// What the drivers need from a device, so that tests can replace it.
pub trait Transport {
    fn set_feature(&self, report: &[u8]) -> io::Result<()>;
    fn get_feature(&self, id: u8, len: usize) -> io::Result<Vec<u8>>;
}

pub struct HidRaw(pub File);

/// Waits until one of the files has something to read, or for `timeout`. Tells for
/// each whether it does; one that was unplugged counts, and then fails to read.
pub fn wait(files: &[&File], timeout: Duration) -> io::Result<Vec<bool>> {
    let timeout = timeout.try_into().map_err(io::Error::other)?;
    let mut fds: Vec<_> = files
        .iter()
        .map(|file| PollFd::new(*file, PollFlags::IN))
        .collect();
    match poll(&mut fds, Some(&timeout)) {
        Ok(_) => Ok(fds.iter().map(|fd| !fd.revents().is_empty()).collect()),
        Err(Errno::INTR) => Ok(vec![false; files.len()]),
        Err(e) => Err(e.into()),
    }
}

const fn hid_ioctl(nr: u64, len: usize) -> u64 {
    // _IOC(_IOC_READ | _IOC_WRITE, 'H', nr, len)
    3 << 30 | (len as u64) << 16 | (b'H' as u64) << 8 | nr
}

impl Transport for HidRaw {
    fn set_feature(&self, report: &[u8]) -> io::Result<()> {
        #[expect(unsafe_code, reason = "there is no safe interface to this ioctl")]
        // SAFETY: HIDIOCSFEATURE only reads `report.len()` bytes, as encoded in
        // the request number, from a live buffer.
        let ret = unsafe {
            libc::ioctl(
                self.0.as_raw_fd(),
                hid_ioctl(0x06, report.len()) as _,
                report.as_ptr(),
            )
        };
        if ret < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn get_feature(&self, id: u8, len: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0; len];
        let first = buf.first_mut().ok_or(ErrorKind::InvalidInput)?;
        *first = id;
        #[expect(unsafe_code, reason = "there is no safe interface to this ioctl")]
        // SAFETY: HIDIOCGFEATURE writes at most `len` bytes, the buffer's size.
        let ret = unsafe {
            libc::ioctl(
                self.0.as_raw_fd(),
                hid_ioctl(0x07, len) as _,
                buf.as_mut_ptr(),
            )
        };
        if ret < 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(ret as usize);
        Ok(buf)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Refuses a number of reports, then keeps the rest.
    struct Flaky(RefCell<(usize, Vec<Vec<u8>>)>);

    impl Transport for Flaky {
        fn set_feature(&self, report: &[u8]) -> io::Result<()> {
            let mut state = self.0.borrow_mut();
            if state.0 > 0 {
                state.0 -= 1;
                return Err(ErrorKind::BrokenPipe.into());
            }
            state.1.push(report.to_vec());
            Ok(())
        }

        fn get_feature(&self, _: u8, _: usize) -> io::Result<Vec<u8>> {
            Err(ErrorKind::Unsupported.into())
        }
    }

    #[test]
    fn refused_reports_are_sent_again() {
        let io = Flaky(RefCell::new((RETRIES - 1, Vec::new())));
        send(&io, &[1, 2], Duration::ZERO).unwrap();
        assert_eq!(io.0.borrow().1, [[1, 2]]);
        let io = Flaky(RefCell::new((RETRIES, Vec::new())));
        assert!(send(&io, &[1, 2], Duration::ZERO).is_err());
        assert!(io.0.borrow().1.is_empty());
    }
}
