//! Ограниченная выборка и k-means++ в OKLab.
use crate::{color::Rgb, generator::Random, palette::MAX_COLORS};
use image::{GenericImageView, Rgba};

type Lab = [f32; 3];
const MAX_SAMPLES: u64 = 16_384;
const MERGE_DISTANCE: f32 = 0.035;

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Dominant {
    pub color: Rgb,
    pub share: f32,
}

pub fn sample(img: &impl GenericImageView<Pixel = Rgba<u8>>) -> Vec<Lab> {
    let (w, h) = img.dimensions();
    let total = u64::from(w) * u64::from(h);
    let count = total.min(MAX_SAMPLES);
    let mut rng = Random(523);
    let mut out = Vec::with_capacity(count as usize);
    // По одному исходному пикселю на интервал: не усредняем прозрачный фон с краем объекта.
    for i in 0..count {
        let j = ((i as f64 + rng.unit()) * total as f64 / count as f64) as u64;
        let [r, g, b, a] = img
            .get_pixel((j % w as u64) as u32, (j / w as u64) as u32)
            .0;
        if a >= 128 {
            out.push(Rgb::new(r, g, b).oklab());
        }
    }
    // У маленькой непрозрачной детали на большом холсте выборка может целиком попасть в фон.
    if out.is_empty() && total > count {
        out.extend(
            img.pixels()
                .filter_map(|(_, _, p)| {
                    let [r, g, b, a] = p.0;
                    (a >= 128).then(|| Rgb::new(r, g, b).oklab())
                })
                .take(MAX_SAMPLES as usize),
        );
    }
    out
}

fn dist2(a: Lab, b: Lab) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn srgb([l, a, b]: Lab) -> Rgb {
    let x = (l + 0.39633778 * a + 0.21580376 * b).powi(3);
    let y = (l - 0.105561346 * a - 0.06385417 * b).powi(3);
    let z = (l - 0.08948418 * a - 1.2914855 * b).powi(3);
    let encode = |v: f32| {
        let f = if v <= 0.0031308 {
            12.92 * v
        } else {
            1.055 * v.powf(1. / 2.4) - 0.055
        };
        (f * 255.).round().clamp(0., 255.) as u8
    };
    Rgb::new(
        encode(4.0767417 * x - 3.3077116 * y + 0.23096994 * z),
        encode(-1.268438 * x + 2.6097574 * y - 0.3413194 * z),
        encode(-0.0041960863 * x - 0.7034186 * y + 1.7076147 * z),
    )
}

fn seed_centers(samples: &[Lab], k: usize) -> Vec<Lab> {
    let mut rng = Random(42);
    let mut centers = vec![samples[(rng.unit() * samples.len() as f64) as usize]];
    let mut weights = vec![f32::INFINITY; samples.len()];
    while centers.len() < k {
        let last = centers[centers.len() - 1];
        let mut total = 0.;
        for (weight, &p) in weights.iter_mut().zip(samples) {
            *weight = weight.min(dist2(p, last));
            total += f64::from(*weight);
        }
        let mut target = total * rng.unit();
        let Some(idx) = weights.iter().position(|&w| {
            target -= f64::from(w);
            target < 0.
        }) else {
            break;
        };
        centers.push(samples[idx]);
    }
    centers
}

pub fn extract_colors(samples: &[Lab], k: usize) -> Vec<Dominant> {
    if samples.is_empty() || k == 0 {
        return vec![];
    }
    let mut centers = seed_centers(samples, k.min(MAX_COLORS));
    let n = centers.len();
    let mut counts = vec![0usize; n];
    for _ in 0..24 {
        let mut sums = vec![[0f64; 3]; n];
        counts.fill(0);
        for &p in samples {
            let mut best = 0;
            let mut nearest = f32::INFINITY;
            for (i, &c) in centers.iter().enumerate() {
                let d = dist2(p, c);
                if d < nearest {
                    best = i;
                    nearest = d;
                }
            }
            counts[best] += 1;
            for (sum, ch) in sums[best].iter_mut().zip(p) {
                *sum += f64::from(ch);
            }
        }
        let mut changed = false;
        for i in 0..n {
            if counts[i] == 0 {
                continue;
            }
            let next = sums[i].map(|s| (s / counts[i] as f64) as f32);
            changed |= dist2(centers[i], next) > 1e-10;
            centers[i] = next;
        }
        if !changed {
            break;
        }
    }
    let mut groups: Vec<_> = centers
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 0)
        .collect();
    // После слияния проверяем новый взвешенный центр со всеми соседями.
    while let Some((i, j)) = (0..groups.len()).find_map(|i| {
        (i + 1..groups.len())
            .find(|&j| dist2(groups[i].0, groups[j].0) < MERGE_DISTANCE.powi(2))
            .map(|j| (i, j))
    }) {
        let (b, nb) = groups.remove(j);
        let (a, na) = groups[i];
        groups[i] = (
            std::array::from_fn(|ch| (a[ch] * na as f32 + b[ch] * nb as f32) / (na + nb) as f32),
            na + nb,
        );
    }
    groups.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    groups
        .into_iter()
        .map(|(lab, count)| Dominant {
            color: srgb(lab),
            share: count as f32 / samples.len() as f32,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::RgbaImage;

    #[test]
    fn exact_srgb_roundtrip() {
        for c in [
            Rgb::new(0, 0, 0),
            Rgb::new(255, 255, 255),
            Rgb::new(12, 65, 123),
            Rgb::new(0, 255, 0),
        ] {
            assert_eq!(srgb(c.oklab()), c);
        }
    }

    #[test]
    fn deterministic_on_large_gradient() {
        let img = RgbaImage::from_fn(2500, 1400, |x, y| Rgba([x as u8, y as u8, 54, 255]));
        let pixels = sample(&img);
        assert_eq!(pixels.len(), MAX_SAMPLES as usize);
        let colors = extract_colors(&pixels, 8);
        assert_eq!(colors, extract_colors(&sample(&img), 8));
        assert!(colors.windows(2).all(|pair| pair[0].share >= pair[1].share));
        assert!((colors.iter().map(|c| c.share).sum::<f32>() - 1.).abs() < 1e-5);
    }

    #[test]
    fn merges_neighbors_and_keeps_shares() {
        let img = RgbaImage::from_fn(4, 1, |x, _| match x {
            0 => Rgba([0, 0, 255, 255]),
            1 => Rgba([254, 2, 2, 255]),
            _ => Rgba([255, 0, 0, 255]),
        });
        let colors = extract_colors(&sample(&img), 6);
        assert_eq!(colors.len(), 2);
        assert_eq!((colors[0].share, colors[1].share), (0.75, 0.25));
    }

    #[test]
    fn alpha_threshold_and_uniform_color() {
        let img = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([255, 0, 0, 127])
            } else {
                Rgba([1, 2, 3, 128])
            }
        });
        assert_eq!(
            extract_colors(&sample(&img), 8),
            [Dominant {
                color: Rgb::new(1, 2, 3),
                share: 1.
            }]
        );
    }

    #[test]
    fn finds_tiny_opaque_detail() {
        let mut img = RgbaImage::new(1024, 1024);
        img.put_pixel(47, 56, Rgba([255, 0, 0, 255]));
        assert_eq!(sample(&img), [Rgb::new(255, 0, 0).oklab()]);
    }

    #[test]
    fn empty_inputs_are_safe() {
        assert!(sample(&RgbaImage::new(0, 0)).is_empty());
        assert!(extract_colors(&[[1., 0., 0.]], 0).is_empty());
    }

    #[test]
    fn extract_finds_three_dominant_colors() {
        let mut img = image::RgbaImage::new(30, 10);
        for y in 0..10 {
            for x in 0..30 {
                let c = match x / 10 {
                    0 => [220u8, 40, 40, 255],
                    1 => [40, 200, 60, 255],
                    _ => [40, 60, 220, 255],
                };
                img.put_pixel(x, y, image::Rgba(c));
            }
        }
        let got = extract_colors(&sample(&img), 3);
        assert_eq!(got.len(), 3);
        let has = |c: Rgb| {
            got.iter().any(|g| {
                (g.color.r as i32 - c.r as i32).abs() < 12
                    && (g.color.g as i32 - c.g as i32).abs() < 12
                    && (g.color.b as i32 - c.b as i32).abs() < 12
            })
        };
        assert!(has(Rgb::new(220, 40, 40)));
        assert!(has(Rgb::new(40, 200, 60)));
        assert!(has(Rgb::new(40, 60, 220)));
    }

    #[test]
    fn extract_skips_transparent_and_handles_empty() {
        let img = image::RgbaImage::new(4, 4);
        assert!(extract_colors(&sample(&img), 6).is_empty());
    }
}
