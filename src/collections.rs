//! Подборки независимы от избранного. Записываем только явные снимки пользователя.
use crate::{
    model, open_external_url, palette, rgb, set_status, sphere::SphereParams, swatch, AppWindow,
    Rgb, SphereSettings, StudioLight, WorkItem,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, Model};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize)]
struct Work {
    name: String,
    items: Vec<Item>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
enum Item {
    Palette(Vec<Rgb>),
    Reference {
        title: String,
        author: String,
        license: String,
        source: String,
        link: String,
        colors: Vec<Rgb>,
    },
    Studio(SphereParams),
}

impl From<SphereParams> for SphereSettings {
    fn from(s: SphereParams) -> Self {
        let [key, fill, rim] = s.lights.map(|lamp| StudioLight {
            hex: lamp.color.to_hex().into(),
            enabled: lamp.enabled,
            intensity: (lamp.intensity * 100.).clamp(0., 200.),
            azimuth: lamp.azimuth.clamp(-180., 180.),
            elevation: lamp.elevation.clamp(-90., 90.),
        });
        Self {
            key,
            fill,
            rim,
            neutral: s.neutral,
            reflection: s.reflection.to_hex().into(),
            base: s.base.to_hex().into(),
            roughness: s.roughness.clamp(0., 1.),
            material: s.material.clamp(0, 2),
            size: 480,
        }
    }
}

pub fn path() -> PathBuf {
    palette::data_dir().join("collections.json")
}

fn load(path: &Path) -> Result<Vec<Work>> {
    ensure!(path.is_absolute(), "Недоступна папка профиля");
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        file.metadata()?.len() <= 16 * 1024 * 1024,
        "Файл подборок больше 16 МБ"
    );
    let works: Vec<Work> = serde_json::from_reader(std::io::BufReader::new(file))?;
    for work in &works {
        for item in &work.items {
            if let Item::Palette(colors) | Item::Reference { colors, .. } = item {
                ensure!(
                    (1..=palette::MAX_COLORS).contains(&colors.len()),
                    "Неверное число цветов в подборке"
                );
            }
        }
    }
    Ok(works)
}

fn save(path: &Path, name: &str, create: bool, item: Option<Item>) -> Result<Vec<Work>> {
    ensure!(path.is_absolute(), "Недоступна папка профиля");
    ensure!(
        !name.is_empty() && name.chars().count() <= 64,
        "Введите название от 1 до 64 символов"
    );
    let _lock = palette::acquire_library_lock(path)?;
    let mut works = load(path)?;
    let index = works.iter().position(|w| w.name == name);
    let mut work = if create {
        ensure!(
            index.is_none(),
            "Такая подборка уже есть. Выберите её в списке."
        );
        Work {
            name: name.to_owned(),
            items: Vec::new(),
        }
    } else {
        works.remove(
            index.ok_or_else(|| anyhow::anyhow!("Подборка не найдена. Откройте её заново."))?,
        )
    };
    if let Some(item) = item {
        ensure!(!work.items.contains(&item), "Уже есть в подборке");
        work.items.insert(0, item);
    }
    works.insert(0, work);
    let data = serde_json::to_vec(&works)?;
    ensure!(
        data.len() <= 16 * 1024 * 1024,
        "Для новой записи превышен лимит подборок 16 МБ"
    );
    palette::atomic_write(path, &data)?;
    Ok(works)
}

fn public_link(link: &str) -> &str {
    let path = link.split(['?', '#']).next().unwrap_or_default();
    let host = path
        .strip_prefix("https://")
        .or_else(|| path.strip_prefix("http://"))
        .unwrap_or_default()
        .split('/')
        .next()
        .unwrap_or_default();
    if host.is_empty()
        || host.contains('@')
        || path.contains(['\\', '"'])
        || path.chars().any(char::is_control)
    {
        ""
    } else {
        path
    }
}

fn display(ui: &AppWindow, works: &[Work], name: &str) {
    ui.set_work_names(model(works.iter().map(|w| w.name.as_str().into())));
    let Some(w) = works
        .iter()
        .find(|w| w.name == name)
        .or_else(|| works.first())
    else {
        return;
    };
    ui.set_work_name(w.name.as_str().into());
    ui.set_work_items(model(w.items.iter().map(|item| {
        let mut row = WorkItem::default();
        match item {
            Item::Palette(colors) => {
                row.title = "Рабочая палитра".into();
                row.colors = model(colors.iter().copied().map(swatch));
            }
            Item::Reference {
                title,
                author,
                source,
                link,
                license,
                colors,
            } => {
                row.title = title.as_str().into();
                row.details = format!("{author} · {source} · {license}").into();
                row.link = public_link(link).into();
                row.colors = model(colors.iter().copied().map(swatch));
            }
            Item::Studio(studio) => {
                row.title = format!(
                    "Сфера · {} · {}",
                    studio.base.to_hex(),
                    match studio.material {
                        1 => "Глянец",
                        2 => "Металл",
                        _ => "Матовый",
                    }
                )
                .into();
                row.details = format!(
                    "{} · ламп включено {}",
                    if studio.neutral {
                        "Нейтральный свет"
                    } else {
                        "Цветной свет"
                    },
                    studio.lights.iter().filter(|l| l.enabled).count()
                )
                .into();
                row.studio = (*studio).into();
            }
        }
        row
    })));
}

pub fn setup(ui: &AppWindow) {
    let weak = ui.as_weak();
    ui.on_open_work(move |name| {
        let Some(ui) = weak.upgrade() else { return };
        match load(&path()) {
            Ok(works) => display(&ui, &works, &name),
            Err(e) => set_status(&ui, format!("Не удалось открыть подборки: {e}")),
        }
    });
    ui.invoke_open_work("".into());
    let weak = ui.as_weak();
    ui.on_save_work(move |name, kind| {
        let Some(ui) = weak.upgrade() else { return };
        let name = name.trim();
        let item = match kind {
            1 if ui.get_search_selected() >= 0 => Some(Item::Reference {
                title: ui.get_ref_title().to_string(),
                author: ui.get_ref_author().to_string(),
                source: ui.get_ref_source().to_string(),
                license: ui.get_ref_license().to_string(),
                link: public_link(&ui.get_ref_link()).to_string(),
                colors: ui.get_ref_palette().iter().map(|c| rgb(&c)).collect(),
            }),
            2 => Some(Item::Studio(SphereParams {
                size: 0,
                ..ui.get_studio().into()
            })),
            _ if ui.get_palette().row_count() > 0 => Some(Item::Palette(
                ui.get_palette().iter().map(|c| rgb(&c)).collect(),
            )),
            _ if kind < 0 => None,
            _ => return,
        };
        match save(&path(), name, kind < 0, item) {
            Ok(works) => {
                display(&ui, &works, name);
                if kind < 0 {
                    ui.set_work_draft("".into());
                }
                set_status(&ui, format!("Сохранено в подборке «{name}»"));
            }
            Err(e) => set_status(&ui, format!("Подборки · {e}")),
        }
    });
    let weak = ui.as_weak();
    ui.on_open_work_link(move |link| {
        if let Some(ui) = weak.upgrade() {
            if let Err(e) = open_external_url(public_link(&link)) {
                set_status(&ui, format!("Не удалось открыть ссылку: {e}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn work_updates_preserve_other_entries_and_bad_json() {
        let path = std::env::temp_dir().join(format!(
            "colour-work-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let palette = || Item::Palette(vec![Rgb::new(1, 2, 3)]);
        save(&path, "A", true, Some(palette())).unwrap();
        save(&path, "B", true, None).unwrap();
        let s = SphereSettings {
            neutral: true,
            fill: StudioLight {
                enabled: true,
                hex: "#FEDCBA".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        save(&path, "A", false, Some(Item::Studio(s.into()))).unwrap();
        let w = load(&path).unwrap();
        assert_eq!(w.len(), 2);
        let Item::Studio(scene) = w[0].items[0] else {
            panic!()
        };
        let settings: SphereSettings = scene.into();
        assert!(settings.neutral && settings.fill.enabled);
        assert_eq!(settings.fill.hex.as_str(), "#FEDCBA");
        assert_eq!(w[0].items[1], palette());
        assert!(save(&path, "A", false, Some(palette())).is_err());
        std::fs::write(&path, "broken").unwrap();
        assert!(save(&path, "A", true, None).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
        std::fs::remove_file(path).unwrap();
        assert_eq!(
            public_link("https://example.org/a?auth=123"),
            "https://example.org/a"
        );
        assert_eq!(public_link("https://user@example.org/"), "");
    }
}
