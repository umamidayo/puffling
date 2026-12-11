//! Color math for the picker: hex text and HSV.

/// `#rrggbb` or `rrggbb`, any case; nothing else.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

pub fn to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

/// `h` in degrees 0..360, `s` and `v` in 0..1.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r, g, b].map(|ch| ((ch + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let [r, g, b] = rgb.map(|c| c as f32 / 255.0);
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        assert_eq!(parse_hex("#A78BFA"), Some([0xa7, 0x8b, 0xfa]));
        assert_eq!(parse_hex("a78bfa"), Some([0xa7, 0x8b, 0xfa]));
        assert_eq!(to_hex([0xa7, 0x8b, 0xfa]), "#a78bfa");
    }

    #[test]
    fn invalid_hex_rejected() {
        for s in ["", "#12", "zzzzzz", "#1234567", "#12345g", "##123456", "+12345"] {
            assert_eq!(parse_hex(s), None, "{s}");
        }
    }

    #[test]
    fn hsv_round_trip_within_one() {
        for rgb in [[255, 0, 0], [124, 108, 246], [15, 17, 23], [0, 0, 0], [255, 255, 255], [52, 211, 153]] {
            let (h, s, v) = rgb_to_hsv(rgb);
            let back = hsv_to_rgb(h, s, v);
            for i in 0..3 {
                assert!((back[i] as i16 - rgb[i] as i16).abs() <= 1, "{rgb:?} -> {back:?}");
            }
        }
    }
}
