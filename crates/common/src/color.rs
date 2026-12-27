//! Colours, 8 bits per component.

pub type Rgb = [u8; 3];

/// Hue, saturation, value, each 0.0..=1.0.
pub type Hsv = [f32; 3];

/// The hue wraps around.
pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
    let channel = |n: f32| {
        let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
        let c = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (c * 255.0).round() as u8
    };
    [channel(5.0), channel(3.0), channel(1.0)]
}

pub fn to_hsv(c: Rgb) -> Hsv {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let hue = if delta == 0.0 {
        0.0
    } else if max == r {
        ((g - b) / delta).rem_euclid(6.0)
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    let saturation = if max == 0.0 { 0.0 } else { delta / max };
    [hue / 6.0, saturation, max]
}

/// Reads `#FF8000`, with or without the `#`.
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some([r, g, b])
}

pub fn to_hex([r, g, b]: Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex() {
        assert_eq!(parse_hex("#0a0Bff"), Some([10, 11, 255]));
        assert_eq!(parse_hex("FF8000"), Some([255, 128, 0]));
        assert_eq!(parse_hex("12345"), None);
        assert_eq!(parse_hex("+12345"), None);
        assert_eq!(parse_hex("ééé"), None);
        assert_eq!(to_hex([10, 11, 255]), "#0A0BFF");
    }

    #[test]
    fn hsv_primaries() {
        assert_eq!(hsv(0.0, 1.0, 1.0), [255, 0, 0]);
        assert_eq!(hsv(1.0 / 3.0, 1.0, 1.0), [0, 255, 0]);
        assert_eq!(hsv(2.0 / 3.0, 1.0, 1.0), [0, 0, 255]);
        assert_eq!(hsv(0.3, 0.0, 1.0), [255, 255, 255]);
    }

    #[test]
    fn hsv_round_trip() {
        for c in [
            [255, 0, 0],
            [12, 200, 77],
            [250, 3, 106],
            [9, 9, 9],
            [0, 0, 0],
        ] {
            let [h, s, v] = to_hsv(c);
            assert_eq!(hsv(h, s, v), c);
        }
    }
}
