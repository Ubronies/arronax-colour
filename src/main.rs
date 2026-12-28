#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod color;
mod palette;
mod update;

slint::include_modules!();

use color::Rgb;
use palette::Palette as PaletteData;
use slint::{Image, ModelRc, SharedPixelBuffer, VecModel};
use std::cell::RefCell;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WHEEL: u32 = 220;
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct State {
    color: Rgb,
    palette: Vec<Rgb>,
    saved: Vec<PaletteData>,
    photo: Option<PathBuf>,
}

impl State {
    fn new() -> Self {
        let presets = palette::presets();
        let color = Rgb::new(124, 92, 255);
        let palette = presets.first().map(|p| p.rgb()).unwrap_or_default();
        let saved = palette::load_saved(&palette::palettes_path());
        Self { color, palette, saved, photo: None }
    }
}

fn wheel_image() -> Image {
    let n = WHEEL;
    let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(n, n);
    let bytes = buf.make_mut_bytes();
    let c = (n as f32 - 1.0) / 2.0;
    let radius = c - 1.0;
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let i = ((y * n + x) as usize) * 4;
            if d <= radius {
                let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                let rgb = Rgb::from_hsv(hue, (d / radius).min(1.0), 1.0);
                bytes[i] = rgb.r;
                bytes[i + 1] = rgb.g;
                bytes[i + 2] = rgb.b;
                bytes[i + 3] = 255;
            }
        }
    }
    Image::from_rgba8(buf)
}

fn rgba_to_slint(img: &image::RgbaImage) -> Image {
    let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(img.width(), img.height());
    buf.make_mut_bytes().copy_from_slice(img.as_raw());
    Image::from_rgba8(buf)
}

fn swatch_model(colors: &[Rgb]) -> ModelRc<Swatch> {
    let rows: Vec<Swatch> = colors
        .iter()
        .map(|c| Swatch { hex: c.to_hex().into(), color: c.to_slint() })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn row_model(list: &[PaletteData]) -> ModelRc<PaletteRow> {
    let empty = slint::Color::from_rgb_u8(34, 39, 54);
    let rows: Vec<PaletteRow> = list
        .iter()
        .map(|p| {
            let c: Vec<Rgb> = p.rgb();
            let g = |i: usize| c.get(i).map(|x| x.to_slint()).unwrap_or(empty);
            PaletteRow {
                name: p.name.clone().into(),
                c0: g(0),
                c1: g(1),
                c2: g(2),
                c3: g(3),
                c4: g(4),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn sync_color(ui: &AppWindow, st: &State) {
    let (h, s, v) = st.color.to_hsv();
    ui.set_current_color(st.color.to_slint());
    ui.set_hex_text(st.color.to_hex().into());
    ui.set_hue(h.round() as i32);
    ui.set_sat((s * 100.0).round() as i32);
    ui.set_val((v * 100.0).round() as i32);
    ui.set_red(st.color.r as i32);
    ui.set_green(st.color.g as i32);
    ui.set_blue(st.color.b as i32);
}

fn sync_palette(ui: &AppWindow, st: &State) {
    ui.set_palette(swatch_model(&st.palette));
}

fn sync_saved(ui: &AppWindow, st: &State) {
    ui.set_saved(row_model(&st.saved));
}

fn set_status(ui: &AppWindow, text: impl Into<slint::SharedString>) {
    ui.set_status(text.into());
}

fn copy_text(text: &str) {
    let Ok(mut child) = std::process::Command::new("cmd")
        .args(["/C", "clip"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    let _ = child.wait();
}

fn next_palette_name(saved: &[PaletteData]) -> String {
    for n in 1.. {
        let name = format!("Моя палитра {n}");
        if !saved.iter().any(|p| p.name == name) {
            return name;
        }
    }
    unreachable!()
}

fn start_check(
    weak: slint::Weak<AppWindow>,
    pending: Arc<Mutex<Option<update::ReleaseInfo>>>,
    quiet: bool,
) {
    if let Some(ui) = weak.upgrade() {
        ui.set_update_busy(true);
        if !quiet {
            ui.set_update_text("Проверка…".into());
        }
    }
    std::thread::spawn(move || {
        let res = update::check();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_update_busy(false);
            match res {
                Ok(Some(info)) => {
                    ui.set_update_available(true);
                    ui.set_update_text(format!("Доступна версия {}", info.version).into());
                    if !quiet {
                        ui.set_status(format!("Вышла версия {} — нажмите «Установить»", info.version).into());
                    }
                    if let Ok(mut slot) = pending.lock() {
                        *slot = Some(info);
                    }
                }
                Ok(None) => {
                    if !quiet {
                        ui.set_update_available(false);
                        ui.set_update_text(format!("У вас последняя версия ({VERSION})").into());
                        ui.set_status("Обновлений нет".into());
                    }
                }
                Err(e) => {
                    if !quiet {
                        ui.set_update_text("Не удалось проверить".into());
                        ui.set_status(format!("Проверка обновлений: {e}").into());
                    }
                }
            }
        });
    });
}

fn main() -> anyhow::Result<()> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(State::new()));
    let pending: Arc<Mutex<Option<update::ReleaseInfo>>> = Arc::new(Mutex::new(None));

    ui.set_wheel(wheel_image());
    ui.set_presets(row_model(&palette::presets()));
    ui.set_app_version(VERSION.into());
    {
        let st = state.borrow();
        sync_color(&ui, &st);
        sync_palette(&ui, &st);
        sync_saved(&ui, &st);
    }

    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_pick_wheel(move |x, y, size| {
            let Some(ui) = w.upgrade() else { return };
            let half = size / 2.0;
            let dx = x - half;
            let dy = y - half;
            let radius = (half - 2.0).max(1.0);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius + 4.0 {
                return;
            }
            let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            let sat = (dist / radius).clamp(0.0, 1.0);
            let mut s = st.borrow_mut();
            let (_, _, v) = s.color.to_hsv();
            s.color = Rgb::from_hsv(hue, sat, v);
            sync_color(&ui, &s);
            set_status(&ui, format!("Выбран цвет {}", s.color.to_hex()));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_set_hsv(move |h, sat, v| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.color = Rgb::from_hsv(h as f32, sat as f32 / 100.0, v as f32 / 100.0);
            sync_color(&ui, &s);
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_hex_edited(move |text| {
            let Some(ui) = w.upgrade() else { return };
            let Some(c) = Rgb::from_hex(&text) else {
                set_status(&ui, "HEX должен быть вида #RRGGBB или #RGB");
                return;
            };
            let mut s = st.borrow_mut();
            s.color = c;
            sync_color(&ui, &s);
            set_status(&ui, format!("Выбран цвет {}", c.to_hex()));
        });
    }
    {
        let w = ui.as_weak();
        let st = state.clone();
        ui.on_copy_current(move || {
            let Some(ui) = w.upgrade() else { return };
            let hex = st.borrow().color.to_hex();
            copy_text(&hex);
            set_status(&ui, format!("Скопировано {hex}"));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_add_color(move || {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            let c = s.color;
            if s.palette.contains(&c) {
                set_status(&ui, format!("Цвет {} уже есть в палитре", c.to_hex()));
            } else if s.palette.len() >= palette::MAX_COLORS {
                set_status(&ui, format!("В палитре уже {} цветов — уберите лишний", palette::MAX_COLORS));
            } else {
                s.palette.push(c);
                sync_palette(&ui, &s);
                set_status(&ui, format!("Добавлен {}", c.to_hex()));
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_remove_color(move |i| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            let idx = i as usize;
            if idx < s.palette.len() {
                let c = s.palette.remove(idx);
                sync_palette(&ui, &s);
                set_status(&ui, format!("Убран {}", c.to_hex()));
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_pick_swatch(move |i| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(c) = s.palette.get(i as usize).copied() {
                s.color = c;
                sync_color(&ui, &s);
                set_status(&ui, format!("Выбран цвет {}", c.to_hex()));
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_copy_swatch(move |i| {
            let Some(ui) = w.upgrade() else { return };
            if let Some(c) = st.borrow().palette.get(i as usize).copied() {
                let hex = c.to_hex();
                copy_text(&hex);
                set_status(&ui, format!("Скопировано {hex}"));
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_copy_palette(move || {
            let Some(ui) = w.upgrade() else { return };
            let text: Vec<String> = st.borrow().palette.iter().map(|c| c.to_hex()).collect();
            if text.is_empty() {
                set_status(&ui, "Палитра пуста — нечего копировать");
                return;
            }
            let joined = text.join(" ");
            copy_text(&joined);
            set_status(&ui, format!("Скопирована палитра: {joined}"));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_clear_palette(move || {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.palette.clear();
            sync_palette(&ui, &s);
            set_status(&ui, "Палитра очищена");
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_harmony(move |kind| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            let colors = color::harmony(s.color, kind.as_str());
            let title = match kind.as_str() {
                "complementary" => "Комплементарная",
                "analogous" => "Аналоговая",
                "triadic" => "Триада",
                "split" => "Сплит-комплементарная",
                "tetradic" => "Тетрада",
                _ => "Гармония",
            };
            s.palette = colors;
            sync_palette(&ui, &s);
            set_status(&ui, format!("{title}: {} цветов", s.palette.len()));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_save_palette(move || {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.palette.is_empty() {
                set_status(&ui, "Палитра пуста — добавьте цвета перед сохранением");
                return;
            }
            let name = next_palette_name(&s.saved);
            let data = PaletteData::from_rgb(&name, &s.palette);
            s.saved.push(data);
            match palette::save_all(&palette::palettes_path(), &s.saved) {
                Ok(()) => {
                    sync_saved(&ui, &s);
                    set_status(&ui, format!("Палитра «{name}» сохранена"));
                }
                Err(e) => {
                    s.saved.pop();
                    set_status(&ui, format!("Не удалось сохранить: {e}"));
                }
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_load_preset(move |i| {
            let Some(ui) = w.upgrade() else { return };
            let list = palette::presets();
            let Some(p) = list.get(i as usize) else { return };
            let mut s = st.borrow_mut();
            s.palette = p.rgb();
            sync_palette(&ui, &s);
            set_status(&ui, format!("Загружена палитра «{}»", p.name));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_load_saved(move |i| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(p) = s.saved.get(i as usize).cloned() else { return };
            s.palette = p.rgb();
            sync_palette(&ui, &s);
            set_status(&ui, format!("Загружена палитра «{}»", p.name));
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_delete_saved(move |i| {
            let Some(ui) = w.upgrade() else { return };
            let mut s = st.borrow_mut();
            let idx = i as usize;
            if idx >= s.saved.len() {
                return;
            }
            let removed = s.saved.remove(idx);
            if let Err(e) = palette::save_all(&palette::palettes_path(), &s.saved) {
                s.saved.insert(idx, removed);
                set_status(&ui, format!("Не удалось удалить: {e}"));
            } else {
                sync_saved(&ui, &s);
                set_status(&ui, "Сохранённая палитра удалена");
            }
        });
    }
    {
        let st = state.clone();
        let w = ui.as_weak();
        ui.on_pick_image(move || {
            let Some(ui) = w.upgrade() else { return };
            let Some(path) = rfd::FileDialog::new()
                .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "bmp"])
                .pick_file()
            else {
                return;
            };
            let decoded = match image::open(&path) {
                Ok(img) => img,
                Err(e) => {
                    set_status(&ui, format!("Не удалось открыть изображение: {e}"));
                    return;
                }
            };
            let thumb = decoded.thumbnail(160, 160).to_rgba8();
            let colors = palette::extract_colors(&thumb, 6);
            if colors.is_empty() {
                set_status(&ui, "В изображении нет видимых пикселей");
                return;
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "изображение".into());
            let mut s = st.borrow_mut();
            s.palette = colors;
            s.photo = Some(path);
            sync_palette(&ui, &s);
            let count = s.palette.len();
            ui.set_photo(rgba_to_slint(&thumb));
            ui.set_has_photo(true);
            ui.set_photo_name(name.clone().into());
            set_status(&ui, format!("Извлечено {count} цветов из «{name}»"));
        });
    }
    {
        let w = ui.as_weak();
        let p = pending.clone();
        ui.on_check_update(move || start_check(w.clone(), p.clone(), false));
    }
    {
        let w = ui.as_weak();
        let p = pending.clone();
        ui.on_install_update(move || {
            let info = p.lock().ok().and_then(|g| g.clone());
            let Some(info) = info else {
                return;
            };
            let Some(ui) = w.upgrade() else { return };
            ui.set_update_busy(true);
            ui.set_update_text("Загрузка…".into());
            ui.set_status(format!("Скачиваем версию {} с GitHub…", info.version).into());
            let weak = w.clone();
            std::thread::spawn(move || {
                let res = update::download_and_install(&info);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    match res {
                        Ok(()) => {
                            ui.set_update_text("Перезапуск…".into());
                            ui.set_status("Обновление скачано. Приложение закроется и запустится заново.".into());
                            let _ = slint::quit_event_loop();
                        }
                        Err(e) => {
                            ui.set_update_busy(false);
                            ui.set_update_text("Ошибка обновления".into());
                            ui.set_status(format!("Не удалось обновить: {e}").into());
                        }
                    }
                });
            });
        });
    }

    // Тихая проверка обновлений через несколько секунд после старта.
    {
        let weak = ui.as_weak();
        let p = pending.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            start_check(weak, p, true);
        });
    }

    ui.run()?;
    Ok(())
}

