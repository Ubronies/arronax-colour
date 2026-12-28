//! Готовые палитры, извлечение доминирующих цветов и сохранение на диск.

use crate::color::Rgb;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_COLORS: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Palette {
    pub name: String,
    pub colors: Vec<String>,
}

impl Palette {
    pub fn rgb(&self) -> Vec<Rgb> {
        self.colors.iter().filter_map(|h| Rgb::from_hex(h)).collect()
    }

    pub fn from_rgb(name: &str, colors: &[Rgb]) -> Self {
        Self {
            name: name.to_string(),
            colors: colors.iter().map(|c| c.to_hex()).collect(),
        }
    }
}

pub fn presets() -> Vec<Palette> {
    let raw: &[(&str, &[&str])] = &[
        ("Закат", &["#FF6B6B", "#FF8E53", "#FFC93C", "#C44569", "#4A2545"]),
        ("Океан", &["#0B3D91", "#1E88E5", "#4FC3F7", "#A7E8F5", "#F2F7FF"]),
        ("Лес", &["#1B4332", "#2D6A4F", "#40916C", "#95D5B2", "#D8F3DC"]),
        ("Лаванда", &["#2E1A47", "#6A4C93", "#9B72CF", "#CDB4F6", "#F1E9FF"]),
        ("Терракота", &["#5C2E1E", "#A0522D", "#D97742", "#E8B796", "#F6E7D8"]),
        ("Неон", &["#0D0221", "#FF2A6D", "#05D9E8", "#D1F7FF", "#B967FF"]),
        ("Пастель", &["#FFD6E0", "#FFEBB7", "#C7F2A4", "#B9E8F5", "#D7C6F5"]),
        ("Кофе", &["#2B1B12", "#4B2E2B", "#8D5B4C", "#C49A6C", "#F0E0C8"]),
        ("Мята", &["#0E4749", "#2A9D8F", "#83D483", "#D8F3DC", "#F7FFF7"]),
        ("Ягоды", &["#4A0E2E", "#9E1B5B", "#E23E6D", "#FF8FA3", "#FFD6E0"]),
        ("Золото", &["#1C1409", "#7A5C1E", "#C9A227", "#F2D06B", "#FFF4CC"]),
        ("Северное сияние", &["#0B132B", "#1C2541", "#3A506B", "#5BC0BE", "#6FFFE9"]),
        ("Ретро 80-х", &["#2B1055", "#7597DE", "#FF2A85", "#FFC857", "#00E5FF"]),
        ("Минимализм", &["#111111", "#444444", "#888888", "#CCCCCC", "#F5F5F5"]),
        ("Роза и шалфей", &["#9D4E4E", "#D98C8C", "#F2D0C4", "#B7C9B1", "#5F7A61"]),
        ("Сахара", &["#7C4A1E", "#D99A4E", "#F2C57C", "#F7E3B5", "#FFF8E7"]),
    ];
    raw.iter().map(|(name, colors)| Palette::from_rgb(name, &colors.iter().filter_map(|h| Rgb::from_hex(h)).collect::<Vec<_>>())).collect()
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ArronaxColour")
}

pub fn palettes_path() -> PathBuf {
    data_dir().join("palettes.json")
}

pub fn load_saved(path: &Path) -> Vec<Palette> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Пишет через временный файл, чтобы не повредить список при сбое.
pub fn save_all(path: &Path, items: &[Palette]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("Не удалось создать {}", dir.display()))?;
    }
    let json = serde_json::to_vec_pretty(items)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).with_context(|| format!("Не удалось записать {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("Не удалось сохранить {}", path.display()))?;
    Ok(())
}

/// K-means по пикселям: до 6 доминирующих цветов, сначала самые частые.
pub fn extract_colors(img: &image::RgbaImage, k: usize) -> Vec<Rgb> {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || k == 0 {
        return Vec::new();
    }
    let step = (((w as u64 * h as u64) / 12_000).max(1) as u32).max(1);
    let mut pixels: Vec<[f32; 3]> = Vec::new();
    let mut idx = 0u32;
    for y in 0..h {
        for x in 0..w {
            idx += 1;
            if idx % step != 0 && !(x == 0 && y == 0) {
                continue;
            }
            let p = img.get_pixel(x, y);
            if p[3] < 128 {
                continue;
            }
            pixels.push([p[0] as f32, p[1] as f32, p[2] as f32]);
        }
    }
    if pixels.is_empty() {
        return Vec::new();
    }
    let k = k.min(pixels.len()).min(MAX_COLORS);
    // Детерминированный старт: сначала самый насыщенный пиксель, затем самые далёкие от центров.
    let sat = |p: &[f32; 3]| {
        let mx = p[0].max(p[1]).max(p[2]);
        let mn = p[0].min(p[1]).min(p[2]);
        mx - mn
    };
    let mut centers: Vec<[f32; 3]> = Vec::with_capacity(k);
    let first = pixels
        .iter()
        .max_by(|a, b| sat(a).partial_cmp(&sat(b)).unwrap_or(std::cmp::Ordering::Equal))
        .copied()
        .unwrap_or([0.0; 3]);
    centers.push(first);
    while centers.len() < k {
        let far = pixels
            .iter()
            .max_by(|a, b| {
                let da = centers.iter().map(|c| dist2(a, c)).fold(f32::INFINITY, f32::min);
                let db = centers.iter().map(|c| dist2(b, c)).fold(f32::INFINITY, f32::min);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .copied()
            .unwrap_or(first);
        if centers.iter().any(|c| dist2(&far, c) < 1.0) {
            break;
        }
        centers.push(far);
    }
    let k = centers.len();
    let mut counts = vec![0usize; k];
    for _ in 0..14 {
        let mut sums = vec![[0.0f64; 3]; k];
        counts.iter_mut().for_each(|c| *c = 0);
        for p in &pixels {
            let mut best = 0;
            let mut best_d = f32::INFINITY;
            for (i, c) in centers.iter().enumerate() {
                let d = dist2(p, c);
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            counts[best] += 1;
            for j in 0..3 {
                sums[best][j] += p[j] as f64;
            }
        }
        for i in 0..k {
            if counts[i] > 0 {
                for j in 0..3 {
                    centers[i][j] = (sums[i][j] / counts[i] as f64) as f32;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|a, b| counts[*b].cmp(&counts[*a]));
    let mut out: Vec<Rgb> = Vec::new();
    for i in order {
        let c = Rgb::new(
            centers[i][0].round().clamp(0.0, 255.0) as u8,
            centers[i][1].round().clamp(0.0, 255.0) as u8,
            centers[i][2].round().clamp(0.0, 255.0) as u8,
        );
        // Почти одинаковые кластеры схлопываем, чтобы палитра не повторялась.
        if out.iter().any(|o| {
            let dr = o.r as i32 - c.r as i32;
            let dg = o.g as i32 - c.g as i32;
            let db = o.b as i32 - c.b as i32;
            dr * dr + dg * dg + db * db < 300
        }) {
            continue;
        }
        out.push(c);
    }
    out
}

fn dist2(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    dr * dr + dg * dg + db * db
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid_hex() {
        let p = presets();
        assert!(p.len() >= 12);
        for palette in &p {
            assert!(!palette.name.is_empty());
            assert!(palette.colors.len() >= 3);
            for c in &palette.colors {
                assert!(Rgb::from_hex(c).is_some(), "битый цвет {} в {}", c, palette.name);
            }
        }
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("arronax-colour-test-{}", std::process::id()));
        let path = dir.join("palettes.json");
        let _ = std::fs::remove_dir_all(&dir);
        let items = vec![Palette::from_rgb("Тест", &[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)])];
        save_all(&path, &items).unwrap();
        assert_eq!(load_saved(&path), items);
        assert!(load_saved(&dir.join("нет-файла.json")).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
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
        let got = extract_colors(&img, 3);
        assert_eq!(got.len(), 3);
        let has = |c: Rgb| got.iter().any(|g| (g.r as i32 - c.r as i32).abs() < 12 && (g.g as i32 - c.g as i32).abs() < 12 && (g.b as i32 - c.b as i32).abs() < 12);
        assert!(has(Rgb::new(220, 40, 40)));
        assert!(has(Rgb::new(40, 200, 60)));
        assert!(has(Rgb::new(40, 60, 220)));
    }

    #[test]
    fn extract_skips_transparent_and_handles_empty() {
        let img = image::RgbaImage::new(4, 4);
        assert!(extract_colors(&img, 6).is_empty());
    }
}
