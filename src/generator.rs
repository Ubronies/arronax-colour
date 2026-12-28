//! Воспроизводимые варианты с общей схемой тонов и шкалой светлоты.
use crate::color::{offsets, Rgb};

pub const MOODS: [&str; 5] = ["Гармония", "Контраст", "Пастель", "Насыщенная", "Тёмная"];

pub struct Random(pub u64);

impl Random {
    pub fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as f64 / 4294967296.0
    }
}

pub fn generate(mood: usize, seed: u64, locked: &[Option<Rgb>]) -> Vec<Rgb> {
    let mut rng = Random(seed);
    let scheme = ["triadic", "complementary", "analogous", "tetradic", "split"];
    let angles = offsets(scheme.get(mood).copied().unwrap_or(scheme[0]));
    let anchor = locked.iter().enumerate().find_map(|(i, c)| {
        let (h, s, _) = c.as_ref()?.to_hsv();
        (s > 0.05).then_some(h - angles[i % angles.len()])
    });
    let base = anchor.unwrap_or_else(|| rng.unit() as f32 * 360.);
    // Для каждой темы задаём пределы V и насыщенность теней, акцента и светлого края.
    let (low, high, shadow, accent, tint) = match mood {
        1 => (0.16, 1.0, 0.65, 0.96, 0.08),
        2 => (0.73, 1.0, 0.39, 0.34, 0.09),
        3 => (0.39, 1.0, 0.91, 0.96, 0.53),
        4 => (0.12, 0.63, 0.48, 0.76, 0.26),
        _ => (0.28, 0.99, 0.62, 0.74, 0.17),
    };
    let n = locked.len().max(5);
    (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            let h = base + angles[i % angles.len()] + (rng.unit() as f32 - 0.5) * 16.;
            let sat = if t < 0.5 {
                shadow + (accent - shadow) * 2. * t
            } else {
                accent + (tint - accent) * (2. * t - 1.)
            };
            let s = (sat + (rng.unit() as f32 - 0.5) * 0.09).clamp(0.06, 0.98);
            let v = low + (high - low) * (1. - (1. - t).powf(1.6));
            let mut c = Rgb::from_hsv(h, s, v);
            // Синий и жёлтый при одинаковом V различаются по воспринимаемой светлоте.
            let min_light = match mood {
                2 => 0.92,
                4 => 0.64,
                _ => 0.81,
            };
            if i == n - 1 && c.oklab()[0] < min_light {
                c = Rgb::from_hsv(h, s * 0.4, v);
            }
            locked.get(i).copied().flatten().unwrap_or(c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seed_is_repeatable() {
        assert_eq!(generate(0, 42, &[]), generate(0, 42, &[]));
        assert_ne!(generate(0, 42, &[]), generate(0, 43, &[]));
    }

    #[test]
    fn two_locks_keep_position_and_color() {
        let old = generate(1, 1, &[]);
        let next = generate(2, 2, &[Some(old[0]), None, None, Some(old[3])]);
        assert_eq!((next[0], next[3]), (old[0], old[3]));
        assert_ne!(next[2], old[2]);
    }

    #[test]
    fn all_moods_produce_valid_hex() {
        for mood in 0..MOODS.len() {
            let colors = generate(mood, 535, &[]);
            assert_eq!(colors.len(), 5);
            for c in colors {
                assert_eq!(Rgb::from_hex(&c.to_hex()), Some(c));
            }
        }
    }

    #[test]
    fn lightness_span_matches_mood() {
        for (mood, min_span) in [0.42, 0.65, 0.18, 0.37, 0.37].into_iter().enumerate() {
            for seed in 0..1000 {
                let colors = generate(mood, seed, &[]);
                let span = colors[4].oklab()[0] - colors[0].oklab()[0];
                assert!(span >= min_span, "mood {mood}, seed {seed}: {span}");
            }
        }
    }
}
