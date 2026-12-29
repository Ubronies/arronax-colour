//! Готовые палитры, сохранение на диск.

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
        self.colors
            .iter()
            .filter_map(|h| Rgb::from_hex(h))
            .collect()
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
        (
            "Закат",
            &["#FF6B6B", "#FF8E53", "#FFC93C", "#C44569", "#4A2545"],
        ),
        (
            "Океан",
            &["#0B3D91", "#1E88E5", "#4FC3F7", "#A7E8F5", "#F2F7FF"],
        ),
        (
            "Лес",
            &["#1B4332", "#2D6A4F", "#40916C", "#95D5B2", "#D8F3DC"],
        ),
        (
            "Лаванда",
            &["#2E1A47", "#6A4C93", "#9B72CF", "#CDB4F6", "#F1E9FF"],
        ),
        (
            "Терракота",
            &["#5C2E1E", "#A0522D", "#D97742", "#E8B796", "#F6E7D8"],
        ),
        (
            "Неон",
            &["#0D0221", "#FF2A6D", "#05D9E8", "#D1F7FF", "#B967FF"],
        ),
        (
            "Пастель",
            &["#FFD6E0", "#FFEBB7", "#C7F2A4", "#B9E8F5", "#D7C6F5"],
        ),
        (
            "Кофе",
            &["#2B1B12", "#4B2E2B", "#8D5B4C", "#C49A6C", "#F0E0C8"],
        ),
        (
            "Мята",
            &["#0E4749", "#2A9D8F", "#83D483", "#D8F3DC", "#F7FFF7"],
        ),
        (
            "Ягоды",
            &["#4A0E2E", "#9E1B5B", "#E23E6D", "#FF8FA3", "#FFD6E0"],
        ),
        (
            "Золото",
            &["#1C1409", "#7A5C1E", "#C9A227", "#F2D06B", "#FFF4CC"],
        ),
        (
            "Северное сияние",
            &["#0B132B", "#1C2541", "#3A506B", "#5BC0BE", "#6FFFE9"],
        ),
        (
            "Ретро 80-х",
            &["#2B1055", "#7597DE", "#FF2A85", "#FFC857", "#00E5FF"],
        ),
        (
            "Минимализм",
            &["#111111", "#444444", "#888888", "#CCCCCC", "#F5F5F5"],
        ),
        (
            "Роза и шалфей",
            &["#9D4E4E", "#D98C8C", "#F2D0C4", "#B7C9B1", "#5F7A61"],
        ),
        (
            "Сахара",
            &["#7C4A1E", "#D99A4E", "#F2C57C", "#F7E3B5", "#FFF8E7"],
        ),
    ];
    raw.iter()
        .map(|(name, colors)| {
            Palette::from_rgb(
                name,
                &colors
                    .iter()
                    .filter_map(|h| Rgb::from_hex(h))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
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

pub fn load_saved(path: &Path) -> Result<Vec<Palette>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let raw: Vec<Palette> = serde_json::from_slice(&bytes)?;
            // C22: канонизируем HEX при загрузке, отбрасываем битые и лишние цвета,
            // чтобы удаление/сравнение записей не ломалось на неканоничном JSON.
            Ok(raw
                .into_iter()
                .map(|p| {
                    let mut seen = std::collections::HashSet::new();
                    let colors: Vec<String> = p
                        .colors
                        .iter()
                        .filter_map(|h| Rgb::from_hex(h))
                        .map(|c| c.to_hex())
                        .filter(|h| seen.insert(h.clone()))
                        .take(MAX_COLORS)
                        .collect();
                    Palette {
                        name: p.name,
                        colors,
                    }
                })
                .collect())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// Атомарная замена файла: пишем во временный файл рядом и заменяем цель
/// (MoveFileExW с MOVEFILE_REPLACE_EXISTING на Windows).
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = dir.join(format!(".{}.tmp-{}-{nonce}", name, std::process::id()));
    std::fs::write(&tmp, data).with_context(|| format!("Не удалось записать {}", tmp.display()))?;
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let wide = |s: &std::path::Path| -> Vec<u16> {
            s.to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect()
        };
        let w_tmp = wide(&tmp);
        let w_dst = wide(path);
        let ok = unsafe {
            MoveFileExW(
                PCWSTR(w_tmp.as_ptr()),
                PCWSTR(w_dst.as_ptr()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok.is_err() {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("Не удалось заменить {}", path.display());
        }
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| format!("Не удалось сохранить {}", path.display()));
        }
    }
    Ok(())
}

/// Межпроцессная блокировка библиотеки избранного: эксклюзивный lock-файл.
pub struct LibraryLock {
    path: PathBuf,
    file: Option<std::fs::File>,
}

impl Drop for LibraryLock {
    fn drop(&mut self) {
        drop(self.file.take());
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn acquire_library_lock(path: &Path) -> Result<LibraryLock> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let lock_path = path.with_extension("json.lock");
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    for _ in 0..100 {
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(windows)]
        opts.share_mode(0);
        match opts.open(&lock_path) {
            Ok(mut f) => {
                use std::io::Write;
                let _ = writeln!(f, "{}", std::process::id());
                return Ok(LibraryLock {
                    path: lock_path,
                    file: Some(f),
                });
            }
            Err(e) => {
                let busy = e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(32);
                if busy {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                } else {
                    return Err(e).context("Не удалось заблокировать библиотеку избранного");
                }
            }
        }
    }
    anyhow::bail!("Библиотека избранного занята другим экземпляром приложения — повторите позже")
}

/// Пишет через временный файл, чтобы не повредить список при сбое.
pub fn save_all(path: &Path, items: &[Palette]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Не удалось создать {}", dir.display()))?;
    }
    let json = serde_json::to_vec_pretty(items)?;
    atomic_write(path, &json)
        .with_context(|| format!("Не удалось сохранить {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid_hex() {
        let p = presets();
        assert_eq!(p.len(), 16);
        for palette in &p {
            assert!(!palette.name.is_empty());
            assert!(palette.colors.len() >= 3);
            for c in &palette.colors {
                assert!(
                    Rgb::from_hex(c).is_some(),
                    "битый цвет {} в {}",
                    c,
                    palette.name
                );
            }
        }
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("arronax-colour-test-{}", std::process::id()));
        let path = dir.join("palettes.json");
        let _ = std::fs::remove_dir_all(&dir);
        let items = vec![Palette::from_rgb(
            "Тест",
            &[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)],
        )];
        save_all(&path, &items).unwrap();
        assert_eq!(load_saved(&path).unwrap(), items);
        assert!(load_saved(&dir.join("нет-файла.json")).unwrap().is_empty());
        std::fs::write(&path, b"[").unwrap();
        assert!(load_saved(&path).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn load_canonicalizes_hex_and_crops_ninth_color() {
        let dir = std::env::temp_dir().join(format!(
            "arronax-palette-canon-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("palettes.json");
        std::fs::write(&path, r##"[{"name":"Старая","colors":["#abc","#aabbcc","bad","#010203","#010203","#111111","#222222","#333333","#444444","#555555"]}]"##).unwrap();
        let items = load_saved(&path).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].colors.len() <= MAX_COLORS);
        assert_eq!(items[0].colors[0], "#AABBCC");
        assert!(items[0]
            .colors
            .iter()
            .all(|c| c.len() == 7 && c.starts_with('#')));
        assert_eq!(
            items[0].colors.iter().filter(|c| *c == "#010203").count(),
            1
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
