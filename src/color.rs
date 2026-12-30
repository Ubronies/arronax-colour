//! Преобразования цветов и гармонии.

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
        let s = text.trim();
        let s = s.strip_prefix('#').unwrap_or(s);
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let expand = |c: u8| c * 17;
        let byte = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
        match s.len() {
            6 => Some(Self::new(byte(0)?, byte(2)?, byte(4)?)),
            3 => {
                let d = |i: usize| s.as_bytes().get(i).and_then(|b| (*b as char).to_digit(16));
                Some(Self::new(
                    expand(d(0)? as u8),
                    expand(d(1)? as u8),
                    expand(d(2)? as u8),
                ))
            }
            _ => None,
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Возвращает HSV: тон 0..360, насыщенность и яркость 0..1.
    pub fn to_hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
        );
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

    pub fn to_hsl(self) -> (f32, f32, f32) {
        let (h, s, v) = self.to_hsv();
        let l = v * (1.0 - s / 2.0);
        let sat = if l == 0.0 || l == 1.0 {
            0.0
        } else {
            (v - l) / l.min(1.0 - l)
        };
        (h, sat, l)
    }

    pub fn from_hsl(h: f32, s: f32, l: f32) -> Self {
        let v = l + s * l.min(1.0 - l);
        Self::from_hsv(h, if v == 0.0 { 0.0 } else { 2.0 * (1.0 - l / v) }, v)
    }

    pub fn parse_rgb(text: &str) -> Option<Self> {
        let [r, g, b] = triplet(text)?;
        Some(Self::new(r.parse().ok()?, g.parse().ok()?, b.parse().ok()?))
    }

    pub fn parse_hsl(text: &str) -> Option<Self> {
        let [h, s, l] = triplet(text)?;
        let parse = |value: &str, suffix: char, max: f32| {
            let n = value
                .strip_suffix(suffix)
                .unwrap_or(value)
                .parse::<f32>()
                .ok()?;
            (0.0..=max).contains(&n).then_some(n)
        };
        Some(Self::from_hsl(
            parse(h, '°', 360.)?,
            parse(s, '%', 100.)? / 100.,
            parse(l, '%', 100.)? / 100.,
        ))
    }

    pub fn oklab(self) -> [f32; 3] {
        let linear = |channel: u8| {
            let x = channel as f32 / 255.;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let [r, g, b] = [self.r, self.g, self.b].map(linear);
        let l = (0.41222146 * r + 0.53633255 * g + 0.051445995 * b).cbrt();
        let m = (0.2119035 * r + 0.6806995 * g + 0.10739696 * b).cbrt();
        let s = (0.08830246 * r + 0.28171885 * g + 0.6299787 * b).cbrt();
        [
            0.21045426 * l + 0.7936178 * m - 0.004072047 * s,
            1.9779985 * l - 2.4285922 * m + 0.4505937 * s,
            0.025904037 * l + 0.78277177 * m - 0.80867577 * s,
        ]
    }

    pub fn to_slint(self) -> slint::Color {
        slint::Color::from_rgb_u8(self.r, self.g, self.b)
    }
}

fn triplet(text: &str) -> Option<[&str; 3]> {
    let mut parts = text.split_whitespace();
    let mut comma = text.split(',').map(str::trim);
    let iter: &mut dyn Iterator<Item = &str> = if text.contains(',') {
        &mut comma
    } else {
        &mut parts
    };
    let result = [iter.next()?, iter.next()?, iter.next()?];
    iter.next().is_none().then_some(result)
}

pub fn offsets(kind: &str) -> &'static [f32] {
    match kind {
        "complementary" => &[0.0, 180.0],
        "analogous" => &[0.0, 30.0, -30.0],
        "triadic" => &[0.0, 120.0, 240.0],
        "split" => &[0.0, 150.0, 210.0],
        "tetradic" => &[0.0, 90.0, 180.0, 270.0],
        "rectangle" => &[0.0, 60.0, 180.0, 240.0],
        _ => &[0.0],
    }
}

/// Цвета гармонии вокруг базового. Неизвестный вид возвращает сам цвет.
pub fn harmony(base: Rgb, kind: &str) -> Vec<Rgb> {
    let (h, s, v) = base.to_hsv();
    offsets(kind)
        .iter()
        .map(|d| Rgb::from_hsv(h + d, s, v))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_roundtrip() {
        for c in [
            Rgb::new(0, 0, 0),
            Rgb::new(255, 255, 255),
            Rgb::new(56, 56, 56),
            Rgb::new(1, 159, 216),
            Rgb::new(254, 253, 254),
        ] {
            let (h, s, l) = c.to_hsl();
            assert_eq!(Rgb::from_hsl(h, s, l), c);
        }
    }

    #[test]
    fn parses_rgb_and_hsl() {
        assert_eq!(Rgb::parse_rgb("0 255 0"), Rgb::parse_hsl("120°, 100%, 50%"));
        assert_eq!(Rgb::parse_hsl("360 100 50"), Some(Rgb::new(255, 0, 0)));
        assert_eq!(Rgb::parse_rgb("1, 2, 3"), Some(Rgb::new(1, 2, 3)));
    }

    #[test]
    fn rejects_invalid_channels() {
        for t in [
            "361,50,50",
            "-1 0 0",
            "NaN 100 50",
            "50 101 0",
            "1 2",
            "1,,3",
            "1,2,3,4",
        ] {
            assert!(Rgb::parse_hsl(t).is_none());
        }
        assert!(Rgb::parse_rgb("1 2 256").is_none());
        assert!(Rgb::from_hex("##aaa").is_none());
        assert!(Rgb::from_hex("+A0011").is_none());
    }

    #[test]
    fn oklab_reference_values() {
        for (c, reference) in [
            (Rgb::new(255, 0, 0), [0.62796, 0.22486, 0.12585]),
            (Rgb::new(128, 128, 128), [0.59987, 0., 0.]),
            (Rgb::new(255, 255, 255), [1., 0., 0.]),
        ] {
            for (a, b) in c.oklab().into_iter().zip(reference) {
                assert!((a - b).abs() < 0.0001);
            }
        }
    }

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
        for c in [
            Rgb::new(255, 0, 0),
            Rgb::new(0, 255, 0),
            Rgb::new(0, 0, 255),
            Rgb::new(124, 92, 255),
        ] {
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
        assert_eq!(harmony(base, "rectangle").len(), 4);
        assert_eq!(harmony(base, "complementary")[0], base);
        assert_eq!(harmony(base, "unknown"), vec![base]);
    }

    #[test]
    fn square_and_rectangle_differ_by_angles() {
        let base = Rgb::new(200, 60, 60);
        let (h, _, _) = base.to_hsv();
        let hue = |c: Rgb| c.to_hsv().0;
        let sq = harmony(base, "tetradic");
        assert!((hue(sq[1]) - (h + 90.0).rem_euclid(360.0)).abs() < 1.5);
        let rect = harmony(base, "rectangle");
        assert!((hue(rect[1]) - (h + 60.0).rem_euclid(360.0)).abs() < 1.5);
        assert!((hue(rect[3]) - (h + 240.0).rem_euclid(360.0)).abs() < 1.5);
    }
}
