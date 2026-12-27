//! Reading and writing parts of byte buffers, with errors instead of panics.

use anyhow::{Context, Result};

/// Copies `bytes` into `buf`, starting at `at`. Changes nothing if they do not fit.
pub fn put(buf: &mut [u8], at: usize, bytes: &[u8]) -> Result<()> {
    let size = buf.len();
    let part = at
        .checked_add(bytes.len())
        .and_then(|end| buf.get_mut(at..end))
        .with_context(|| format!("{} bytes at {at} do not fit in {size}", bytes.len()))?;
    for (to, from) in part.iter_mut().zip(bytes) {
        *to = *from;
    }
    Ok(())
}

/// The `N` bytes that start at `at`.
pub fn get<const N: usize>(buf: &[u8], at: usize) -> Result<[u8; N]> {
    buf.get(at..)
        .and_then(|rest| rest.first_chunk())
        .copied()
        .with_context(|| format!("there are no {N} bytes at {at} in {}", buf.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_the_buffer() {
        let mut buf = [0; 4];
        put(&mut buf, 2, &[1, 2]).unwrap();
        assert_eq!(buf, [0, 0, 1, 2]);
        assert!(put(&mut buf, 3, &[9, 9]).is_err());
        assert!(put(&mut buf, usize::MAX, &[9, 9]).is_err());
        assert_eq!(buf, [0, 0, 1, 2]);
        assert_eq!(get(&buf, 1).unwrap(), [0, 1, 2]);
        assert!(get::<2>(&buf, 3).is_err());
        assert!(get::<1>(&buf, 9).is_err());
    }
}
