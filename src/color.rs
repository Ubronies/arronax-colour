//! Преобразования цветов: RGB, HSV, HEX и гармонии.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Понимает `#RRGGBB`, `RRGGBB` и короткий `#RGB`.
    pub fn from_hex(text: &str) -> Option<Self> {
        let s = text.trim().trim_start_matches('#');
        let expand = |c: u8| c * 17;
        let byte = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        match s.len() {
            6 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?)),
            3 => {
                let d = |i: usize| s.as_bytes().get(i).and_then(|b| (*b as char).to_digit(16));
                Some(Self::new(expand(d(0)? as u8), expand(d(1)? as u8), expand(d(2)? as u8)))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Возвращает HSV: тон 0..360, насыщенность и яркость 0..1.
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        let s = if max == 0.0 { 0.0 } else { d / max };
        (h.rem_euclid(360.0), s, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0);
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
        let m = v - c;
        let (r, g, b) = match (h / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let to_u8 = |f: f32| ((f + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Self::new(to_u8(r), to_u8(g), to_u8(b))
    }

    pub fn to_slint(self) -> slint::Color {
        slint::Color::from_rgb_u8(self.r, self.g, self.b)
    }
}

/// Цвета гармонии вокруг базового. Неизвестный вид возвращает сам цвет.
pub fn harmony(base: Rgb, kind: &str) -> Vec<Rgb> {
    let offsets: &[f32] = match kind {
        "complementary" => &[0.0, 180.0],
        "analogous" => &[0.0, 30.0, -30.0],
        "triadic" => &[0.0, 120.0, 240.0],
        "split" => &[0.0, 150.0, 210.0],
        "tetradic" => &[0.0, 90.0, 180.0, 270.0],
        _ => &[0.0],
    };
    let (h, s, v) = base.to_hsv();
    offsets
        .iter()
        .map(|d| Rgb::from_hsv(h + d, s, v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        let c = Rgb::new(0x7c, 0x5c, 0xff);
        assert_eq!(c.to_hex(), "#7C5CFF");
        assert_eq!(Rgb::from_hex("7c5cff"), Some(c));
        assert_eq!(Rgb::from_hex("#7C5CFF"), Some(c));
        assert_eq!(Rgb::from_hex("#fff"), Some(Rgb::new(255, 255, 255)));
        assert_eq!(Rgb::from_hex("nope"), None);
        assert_eq!(Rgb::from_hex("#12345"), None);
    }

    #[test]
    fn hsv_roundtrip_primary_colors() {
        for c in [Rgb::new(255, 0, 0), Rgb::new(0, 255, 0), Rgb::new(0, 0, 255), Rgb::new(124, 92, 255)] {
            let (h, s, v) = c.to_hsv();
            assert_eq!(Rgb::from_hsv(h, s, v), c);
        }
        let (h, _, _) = Rgb::new(255, 0, 0).to_hsv();
        assert!((h - 0.0).abs() < 0.01);
        let (h, _, _) = Rgb::new(0, 0, 255).to_hsv();
        assert!((h - 240.0).abs() < 0.01);
    }

    #[test]
    fn harmonies_have_expected_sizes_and_keep_base() {
        let base = Rgb::new(200, 60, 60);
        assert_eq!(harmony(base, "complementary").len(), 2);
        assert_eq!(harmony(base, "analogous").len(), 3);
        assert_eq!(harmony(base, "triadic").len(), 3);
        assert_eq!(harmony(base, "split").len(), 3);
        assert_eq!(harmony(base, "tetradic").len(), 4);
        assert_eq!(harmony(base, "complementary")[0], base);
        assert_eq!(harmony(base, "unknown"), vec![base]);
    }
}
