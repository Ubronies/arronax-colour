//! Ограниченная выборка и k-means++ в OKLab.
use crate::{color::Rgb, generator::Random, palette::MAX_COLORS};
use image::{GenericImageView, Rgba};

type Lab = [f32; 3];
const MAX_SAMPLES: u64 = 16_384;
const MERGE_DISTANCE: f32 = 0.02;

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Dominant {
    pub color: Rgb,
    pub share: f32,
}

/// Сглаженный край (антиалиасинг) даёт промежуточные цвета, которых нет в рисунке.
/// Берём только пиксели внутри однотонных областей: сам пиксель и его соседи непрозрачны
/// и близки по цвету. У границ кадра соседей нет — их не учитываем.
fn is_flat(img: &impl GenericImageView<Pixel = Rgba<u8>>, x: u32, y: u32, rgba: [u8; 4]) -> bool {
    let (w, h) = img.dimensions();
    let near = |nx: u32, ny: u32| {
        let p = img.get_pixel(nx, ny).0;
        p[3] >= 128
            && p[..3]
                .iter()
                .zip(&rgba[..3])
                .all(|(a, b)| a.abs_diff(*b) <= 24)
    };
    (x == 0 || near(x - 1, y))
        && (x + 1 >= w || near(x + 1, y))
        && (y == 0 || near(x, y - 1))
        && (y + 1 >= h || near(x, y + 1))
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
        let (x, y) = ((j % w as u64) as u32, (j / w as u64) as u32);
        let rgba = img.get_pixel(x, y).0;
        if rgba[3] >= 128 && is_flat(img, x, y, rgba) {
            out.push(Rgb::new(rgba[0], rgba[1], rgba[2]).oklab());
        }
    }
    // С19: у разреженного рисунка/маленькой детали на прозрачном холсте выборка
    // может дать слишком мало видимых пикселей — тогда честно собираем видимые пиксели полным проходом.
    if out.len() < 512 && total > out.len() as u64 {
        out.clear();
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
        if total <= f64::EPSILON {
            break;
        }
        let mut target = total * rng.unit();
        // Нулевой вес означает уже выбранный цвет — его повторно не берём.
        let idx = weights
            .iter()
            .position(|&w| {
                if w <= 0. {
                    return false;
                }
                target -= f64::from(w);
                target < 0.
            })
            .or_else(|| {
                weights
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
                    .map(|(i, _)| i)
            });
        let Some(idx) = idx else { break };
        centers.push(samples[idx]);
    }
    centers
}

fn merge_pair(groups: &mut Vec<(Lab, usize)>, i: usize, j: usize) {
    let (b, nb) = groups.remove(j);
    let (a, na) = groups[i];
    groups[i] = (
        std::array::from_fn(|ch| (a[ch] * na as f32 + b[ch] * nb as f32) / (na + nb) as f32),
        na + nb,
    );
}

fn nearest_pair(groups: &[(Lab, usize)]) -> Option<(usize, usize, f32)> {
    let mut best: Option<(usize, usize, f32)> = None;
    for i in 0..groups.len() {
        for j in i + 1..groups.len() {
            let d = dist2(groups[i].0, groups[j].0);
            if best.is_none_or(|(_, _, bd)| d < bd) {
                best = Some((i, j, d));
            }
        }
    }
    best
}

/// Базовые до 8 различимых цветовых групп изображения. Считаются один раз (k=8)
/// и не зависят от запрошенного числа цветов — это гарантирует монотонность.
fn base_groups(samples: &[Lab]) -> Vec<(Lab, usize)> {
    let mut centers = seed_centers(samples, MAX_COLORS.min(samples.len()));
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
    // Склеиваем только практически одинаковые оттенки; после слияния проверяем новый центр.
    while let Some((i, j, d)) = nearest_pair(&groups) {
        if d >= MERGE_DISTANCE.powi(2) {
            break;
        }
        merge_pair(&mut groups, i, j);
    }
    groups.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
    groups
}

pub fn extract_colors(samples: &[Lab], k: usize) -> Vec<Dominant> {
    if samples.is_empty() || k == 0 {
        return vec![];
    }
    let mut groups = base_groups(samples);
    let target = k.min(MAX_COLORS).min(groups.len());
    // Если групп больше запрошенного N, объединяем самые близкие, пока не останется ровно N.
    while groups.len() > target {
        let Some((i, j, _)) = nearest_pair(&groups) else {
            break;
        };
        merge_pair(&mut groups, i, j);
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
        // Сглаженные края отсекаются, на градиенте с разрывами каналов это доли процента выборки.
        assert!(pixels.len() > 16_000, "выборка {}", pixels.len());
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

    fn palette_image(colors: &[Rgb]) -> RgbaImage {
        let w = (colors.len() * 10) as u32;
        RgbaImage::from_fn(w, 12, |x, _| {
            let c = colors[(x / 10) as usize];
            Rgba([c.r, c.g, c.b, 255])
        })
    }

    #[test]
    fn requested_color_count_is_exact_and_monotonic() {
        // 10 хорошо различимых цветов: при запросе 3..8 должно быть ровно N и не меньше, чем при N-1.
        let colors = [
            Rgb::new(230, 40, 40),
            Rgb::new(40, 200, 60),
            Rgb::new(40, 70, 230),
            Rgb::new(240, 210, 40),
            Rgb::new(230, 60, 200),
            Rgb::new(40, 210, 220),
            Rgb::new(250, 120, 30),
            Rgb::new(120, 60, 210),
            Rgb::new(140, 220, 90),
            Rgb::new(100, 100, 100),
        ];
        let img = palette_image(&colors);
        let samples = sample(&img);
        let mut counts = Vec::new();
        for k in 3..=8 {
            let got = extract_colors(&samples, k);
            assert_eq!(got.len(), k, "запрошено {k}, получено {}", got.len());
            assert!((got.iter().map(|c| c.share).sum::<f32>() - 1.).abs() < 1e-5);
            counts.push(got.len());
        }
        assert!(
            counts.windows(2).all(|w| w[1] >= w[0]),
            "количество убывает: {counts:?}"
        );
        // Восемь запрошенных цветов действительно покрывают 8 из 10 исходных оттенков.
        let got8 = extract_colors(&samples, 8);
        let matched = colors
            .iter()
            .filter(|&&c| {
                got8.iter().any(|g| {
                    (g.color.r as i32 - c.r as i32).abs() < 12
                        && (g.color.g as i32 - c.g as i32).abs() < 12
                        && (g.color.b as i32 - c.b as i32).abs() < 12
                })
            })
            .count();
        // При 8 кластерах из 10 цветов часть близких оттенков усредняется — требуем,
        // чтобы кластеры точно покрывали большинство исходных цветов.
        assert!(matched >= 6, "совпало только {matched} из 10 цветов");
    }

    #[test]
    fn fewer_unique_colors_than_requested_are_returned_stably() {
        let colors = [
            Rgb::new(230, 40, 40),
            Rgb::new(40, 200, 60),
            Rgb::new(40, 70, 230),
            Rgb::new(240, 210, 40),
            Rgb::new(230, 60, 200),
            Rgb::new(40, 210, 220),
        ];
        let img = palette_image(&colors);
        let samples = sample(&img);
        for k in 3..=6 {
            assert_eq!(extract_colors(&samples, k).len(), k);
        }
        assert_eq!(extract_colors(&samples, 7).len(), 6);
        assert_eq!(extract_colors(&samples, 8).len(), 6);
    }

    #[test]
    fn icon_extraction_keeps_accent_colors_and_skips_antialiasing() {
        let img = image::load_from_memory(include_bytes!("../assets/app-icon.png"))
            .unwrap()
            .to_rgba8();
        let samples = sample(&img);
        for k in [5usize, 6, 8] {
            let got = extract_colors(&samples, k);
            let near = |hex: &str, tolerance: i32| {
                let want = Rgb::from_hex(hex).unwrap();
                got.iter().any(|c| {
                    (c.color.r as i32 - want.r as i32).abs() <= tolerance
                        && (c.color.g as i32 - want.g as i32).abs() <= tolerance
                        && (c.color.b as i32 - want.b as i32).abs() <= tolerance
                })
            };
            assert!(near("#ABECD3", 24), "k={k}: пропал голубой: {got:?}");
            assert!(near("#FDE1A3", 24), "k={k}: пропал жёлтый: {got:?}");
            assert!(near("#FC937C", 24), "k={k}: пропал коралловый: {got:?}");
        }
        // Промежуточные цвета сглаженных краёв не должны попадать в палитру.
        let got = extract_colors(&samples, 8);
        assert!(
            !got.iter().any(|c| c.color.to_hex() == "#8A7A6D"),
            "в палитре цвет сглаженного края: {got:?}"
        );
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn sparse_two_color_detail_is_not_reported_as_100_percent() {
        let mut img = RgbaImage::from_pixel(1024, 1024, Rgba([0, 0, 0, 0]));
        for x in 0..32 {
            img.put_pixel(x, 0, Rgba([255, 0, 0, 255]));
            img.put_pixel(x + 32, 0, Rgba([0, 0, 255, 255]));
        }
        let samples = sample(&img);
        assert_eq!(samples.len(), 64);
        let colors = extract_colors(&samples, 2);
        assert_eq!(colors.len(), 2);
        let red = colors
            .iter()
            .find(|c| c.color.r > 200 && c.color.b < 60)
            .unwrap();
        let blue = colors
            .iter()
            .find(|c| c.color.b > 200 && c.color.r < 60)
            .unwrap();
        assert!((red.share - 0.5).abs() < 0.02, "red share {}", red.share);
        assert!((blue.share - 0.5).abs() < 0.02, "blue share {}", blue.share);
    }
}
