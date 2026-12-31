#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod anatomy;
mod collections;
mod color;
mod drop_target;
mod dropdata;
mod extract;
mod generator;
mod palette;
mod search;
mod skull;
mod sphere;
mod update;

slint::include_modules!();

use anyhow::Context;
use color::Rgb;
use image::GenericImageView;
use palette::{Palette as PaletteData, MAX_COLORS};
use slint::winit_030::{
    winit::{
        event::{ElementState, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    EventResult, WinitWindowAccessor,
};
use slint::{Image, Model, ModelRc, SharedPixelBuffer, VecModel};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WHEEL: u32 = 1024;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const HARMONIES: [(&str, &str); 6] = [
    ("Комплементарная", "complementary"),
    ("Аналоговая", "analogous"),
    ("Триада", "triadic"),
    ("Сплит", "split"),
    ("Квадрат", "tetradic"),
    ("Прямоугольник", "rectangle"),
];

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
            if d <= radius + 1.0 {
                let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                let rgb = Rgb::from_hsv(hue, (d / radius).min(1.0), 1.0);
                bytes[i] = rgb.r;
                bytes[i + 1] = rgb.g;
                bytes[i + 2] = rgb.b;
                bytes[i + 3] = ((radius + 1.0 - d).min(1.0) * 255.0) as u8;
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

fn setup_sphere(ui: &AppWindow) {
    // Выбор цвета сферы, ламп и отражений — встроенный Slint-пикер, без системных модальных окон.
    ui.set_sphere_has_picker(true);
    ui.on_sphere_hex(|text| {
        Rgb::from_hex(&text)
            .map(|color| color.to_hex().into())
            .unwrap_or_default()
    });
    ui.on_sphere_color(|text| {
        let Rgb { r, g, b } = Rgb::from_hex(&text).unwrap_or(Rgb::new(0, 0, 0));
        slint::Color::from_rgb_u8(r, g, b)
    });
    ui.on_sphere_rgb(|c| Rgb::new(c.red(), c.green(), c.blue()).to_hex().into());
    ui.on_render_sphere(|settings| {
        let mut params: sphere::SphereParams = settings.into();
        params.size = 96;
        rgba_to_slint(&sphere::render(params))
    });
    // One worker, one outstanding frame pair, no backlog of mouse events.
    type View = (sphere::SphereParams, f32, f32);
    let (send, receive) = std::sync::mpsc::sync_channel::<[Option<View>; 2]>(1);
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for views in receive {
            let [live, reference] = views.map(|view| {
                view.map(|(params, yaw, pitch)| sphere::render_view(params, yaw, pitch))
            });
            if weak
                .upgrade_in_event_loop(move |ui| {
                    if let Some(frame) = live {
                        ui.set_sphere_frame(rgba_to_slint(&frame));
                    }
                    if let Some(frame) = reference {
                        ui.set_sphere_reference_frame(rgba_to_slint(&frame));
                    }
                    ui.set_frame_busy(false);
                    ui.invoke_request_frame();
                })
                .is_err()
            {
                break;
            }
        }
    });
    let previous = std::cell::Cell::new((None, None));
    let weak = ui.as_weak();
    ui.on_refresh_sphere(move |live, reference, comparing, yaw, pitch| {
        let Some(ui) = weak.upgrade() else { return };
        let next = (
            Some((sphere::SphereParams::from(live), yaw, pitch)),
            comparing.then(|| (sphere::SphereParams::from(reference), yaw, pitch)),
        );
        let (last_live, last_reference) = previous.get();
        let views = [
            next.0.filter(|_| next.0 != last_live),
            next.1.filter(|_| next.1 != last_reference),
        ];
        if views != [None, None] {
            if send.try_send(views).is_err() {
                set_status(&ui, "Не удалось обновить предпросмотр сферы");
                return;
            }
            ui.set_frame_busy(true);
        }
        previous.set(next);
    });
    let weak = ui.as_weak();
    ui.on_copy_sphere(move |mut settings, yaw, pitch| {
        let Some(ui) = weak.upgrade() else { return };
        next_copy_generation();
        settings.size = 560;
        match copy_rgba_to_clipboard(&ui, &sphere::render_view(settings.into(), yaw, pitch)) {
            Ok(()) => set_status(
                &ui,
                "Сфера скопирована целиком · 560 × 560 · текущий ракурс",
            ),
            Err(e) => set_status(&ui, format!("Копирование сферы: {e:#}")),
        }
    });
}

#[derive(Clone)]
struct AnatomyRequest {
    viewport: [u32; 2],
    rig: Arc<anatomy::Rig>,
    model: usize,
    pose: anatomy::Pose,
    camera: anatomy::Camera,
    layer: anatomy::Layer,
    selected: Option<usize>,
}

struct AnatomyRuntime {
    viewport: [u32; 2],
    rigs: Vec<Arc<anatomy::Rig>>,
    model: usize,
    bone: usize,
    layer: anatomy::Layer,
    camera: anatomy::Camera,
    animation: Option<usize>,
    /// Текущая позиция на шкале клипа, секунды. Пауза сохраняет её.
    time: f32,
    manual: anatomy::Pose,
}

struct AnatomyUiState {
    model: usize,
    models: Vec<String>,
    bones: Vec<String>,
    bone: usize,
    rotation: [f32; 3],
    yaw: f32,
    pitch: f32,
    animations: Vec<String>,
    animation: i32,
    time: f32,
    duration: f32,
    time_label: String,
    layer: i32,
    info: String,
}

const ANATOMY_FPS: f32 = 24.0;

fn anatomy_clip_time(raw: f32, duration: f32, looping: bool) -> f32 {
    let duration = duration.max(0.001);
    if looping {
        raw.rem_euclid(duration)
    } else {
        raw.clamp(0.0, duration)
    }
}

fn anatomy_time_label(time: f32, duration: f32) -> String {
    let frame = (time * ANATOMY_FPS).round() as i32;
    format!("{time:.2} / {duration:.2} с · кадр {frame}")
}

fn anatomy_effective_pose(rt: &AnatomyRuntime) -> anatomy::Pose {
    let rig = &rt.rigs[rt.model];
    let mut pose = match rt.animation {
        Some(index) => rig.sample_animation(index, rt.time),
        None => anatomy::Pose::for_rig(rig),
    };
    for (i, manual) in rt.manual.rotations.iter().enumerate() {
        if let Some(rot) = pose.rotations.get_mut(i) {
            for k in 0..3 {
                rot[k] += manual[k];
            }
        }
    }
    pose
}

fn anatomy_request(rt: &AnatomyRuntime) -> Option<AnatomyRequest> {
    if rt.viewport.contains(&0) {
        return None;
    }
    let rig = rt.rigs.get(rt.model)?.clone();
    let selected = (rt.bone < rig.bones.len()).then_some(rt.bone);
    Some(AnatomyRequest {
        viewport: rt.viewport,
        pose: anatomy_effective_pose(rt),
        model: rt.model,
        rig,
        camera: rt.camera,
        layer: rt.layer,
        selected,
    })
}

fn anatomy_ui_state(rt: &AnatomyRuntime) -> AnatomyUiState {
    let rig = rt.rigs.get(rt.model);
    let bones: Vec<String> = rig
        .map(|r| (0..r.bones.len()).map(|i| r.bone_label(i)).collect())
        .unwrap_or_default();
    AnatomyUiState {
        model: rt.model,
        models: rt.rigs.iter().map(|r| r.name.clone()).collect(),
        bones,
        bone: rt.bone,
        rotation: rt
            .manual
            .rotations
            .get(rt.bone)
            .copied()
            .unwrap_or([0.0; 3]),
        yaw: rt.camera.yaw,
        pitch: rt.camera.pitch,
        animations: rig
            .map(|r| {
                r.animations
                    .iter()
                    .map(|a| {
                        if a.name.is_empty() {
                            a.id.clone()
                        } else {
                            a.name.clone()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        animation: rt.animation.map(|i| i as i32).unwrap_or(-1),
        time: rt.time,
        duration: rig
            .and_then(|r| rt.animation.and_then(|i| r.animations.get(i)))
            .map(|a| a.duration)
            .unwrap_or(0.0),
        time_label: rig
            .and_then(|r| rt.animation.and_then(|i| r.animations.get(i)))
            .map(|a| anatomy_time_label(rt.time, a.duration))
            .unwrap_or_default(),
        layer: match rt.layer {
            anatomy::Layer::Skeleton => 0,
            anatomy::Layer::Muscles => 1,
            anatomy::Layer::Both => 2,
        },
        info: rig
            .map(|r| {
                format!(
                    "{} · костей: {}, мышц: {}",
                    r.name,
                    r.bones.len(),
                    r.muscles.len()
                )
            })
            .unwrap_or_default(),
    }
}

fn anatomy_apply(ui: &AppWindow, state: AnatomyUiState) {
    ui.set_anatomy_models(model(state.models.into_iter().map(Into::into)));
    ui.set_anatomy_model(state.model as i32);
    ui.set_anatomy_bones(model(state.bones.into_iter().map(Into::into)));
    ui.set_anatomy_bone(state.bone as i32);
    ui.set_anatomy_rx(state.rotation[0]);
    ui.set_anatomy_ry(state.rotation[1]);
    ui.set_anatomy_rz(state.rotation[2]);
    ui.set_anatomy_yaw(state.yaw);
    ui.set_anatomy_pitch(state.pitch);
    ui.set_anatomy_animations(model(state.animations.into_iter().map(Into::into)));
    ui.set_anatomy_animation(state.animation);
    ui.set_anatomy_time(state.time);
    ui.set_anatomy_duration(state.duration);
    ui.set_anatomy_time_label(state.time_label.into());
    ui.set_anatomy_layer(state.layer);
    ui.set_anatomy_info(state.info.into());
}

fn setup_anatomy(ui: &AppWindow) {
    let mut rigs = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("assets").join("anatomy")))
        .map(|dir| anatomy::load_rigs(&dir))
        .unwrap_or_default();
    #[cfg(debug_assertions)]
    if rigs.is_empty() {
        rigs = anatomy::load_rigs(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy"),
        );
    }
    if rigs.is_empty() {
        if let Ok(rig) =
            serde_json::from_str::<anatomy::Rig>(include_str!("../assets/anatomy/demo/meta.json"))
        {
            rigs.push(rig);
        }
    } else {
        // Во внешней папке реальные риги; учебный манекен добавляем только если его нет.
        if !rigs.iter().any(|r| r.id == "demo") {
            if let Ok(rig) = serde_json::from_str::<anatomy::Rig>(include_str!(
                "../assets/anatomy/demo/meta.json"
            )) {
                rigs.push(rig);
            }
        }
    }
    let rigs: Vec<_> = rigs.into_iter().map(Arc::new).collect();
    let first_rig = rigs.first();
    let manual = first_rig
        .map(|r| anatomy::Pose::for_rig(r))
        .unwrap_or_default();
    let runtime = Arc::new(Mutex::new(AnatomyRuntime {
        viewport: [0; 2],
        model: 0,
        bone: 0,
        layer: anatomy::Layer::Both,
        camera: first_rig.map(|r| r.camera()).unwrap_or_default(),
        animation: first_rig.and_then(|r| (!r.animations.is_empty()).then_some(0)),
        time: 0.0,
        rigs,
        manual,
    }));

    let latest: Arc<Mutex<Option<AnatomyRequest>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let request: Arc<dyn Fn(AnatomyRequest) + Send + Sync> = {
        let latest = latest.clone();
        Arc::new(move |req| {
            *latest.lock().unwrap() = Some(req);
            let _ = tx.try_send(());
        })
    };
    let last_frame: Arc<Mutex<Option<(usize, anatomy::Frame)>>> = Arc::new(Mutex::new(None));
    {
        let weak = ui.as_weak();
        let last_frame = last_frame.clone();
        std::thread::spawn(move || {
            for () in rx {
                let Some(req) = latest.lock().unwrap().take() else {
                    continue;
                };
                let img = anatomy::render(
                    &req.rig,
                    &req.pose,
                    req.camera,
                    req.layer,
                    req.selected,
                    req.viewport,
                );
                let last_frame = last_frame.clone();
                if weak
                    .upgrade_in_event_loop(move |ui| {
                        if ui.get_anatomy_model() == req.model as i32 {
                            ui.set_anatomy_frame(rgba_to_slint(&img.image));
                            *last_frame.lock().unwrap() = Some((req.model, img));
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
    }

    let playing = Arc::new(AtomicBool::new(false));
    let play_gen = Arc::new(AtomicU64::new(0));
    let stop_playback = {
        let playing = playing.clone();
        let play_gen = play_gen.clone();
        move || {
            playing.store(false, Ordering::SeqCst);
            play_gen.fetch_add(1, Ordering::SeqCst);
        }
    };

    {
        let (ui_for_sync, rt, request) = (ui.as_weak(), runtime.clone(), request.clone());
        let refresh_request = request.clone();
        let refresh_playing = playing.clone();
        let refresh = move || {
            let rt = rt.lock().unwrap();
            let playing_now = refresh_playing.load(Ordering::SeqCst);
            let req = if playing_now {
                None
            } else {
                anatomy_request(&rt)
            };
            let state = anatomy_ui_state(&rt);
            drop(rt);
            if let Some(ui) = ui_for_sync.upgrade() {
                anatomy_apply(&ui, state);
                ui.set_anatomy_playing(playing_now);
            }
            if let Some(req) = req {
                refresh_request(req);
            }
        };
        let refresh = Arc::new(refresh);
        {
            let rt = runtime.lock().unwrap();
            let state = anatomy_ui_state(&rt);
            anatomy_apply(ui, state);
            if let Some(req) = anatomy_request(&rt) {
                request(req);
            }
        }

        let w = ui.as_weak();
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_orbit(move |dx, dy| {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.camera.yaw = (rt.camera.yaw - dx * 0.10).rem_euclid(360.0);
                    rt.camera.pitch = (rt.camera.pitch + dy * 0.09).clamp(-85.0, 85.0);
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_set_camera(move |yaw, pitch| {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.camera.yaw = yaw.round().rem_euclid(360.0);
                    rt.camera.pitch = pitch.round().clamp(-85.0, 85.0);
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_zoom(move |delta| {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.camera.zoom = (rt.camera.zoom + delta).clamp(0.5, 4.0);
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_reset_view(move || {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.camera = rt.rigs[rt.model].camera();
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let stop = stop_playback.clone();
            let w = w.clone();
            ui.on_anatomy_select_model(move |index| {
                stop();
                {
                    let mut rt = rt.lock().unwrap();
                    if index < 0 || index as usize >= rt.rigs.len() {
                        return;
                    }
                    rt.model = index as usize;
                    rt.camera = rt.rigs[rt.model].camera();
                    rt.bone = 0;
                    rt.animation = (!rt.rigs[rt.model].animations.is_empty()).then_some(0);
                    rt.time = 0.0;
                    rt.manual = anatomy::Pose::for_rig(&rt.rigs[rt.model]);
                }
                refresh();
                if let Some(ui) = w.upgrade() {
                    set_status(&ui, "Модель выбрана. Вращайте её мышью, поза — ползунками.");
                }
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_set_layer(move |layer| {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.layer = match layer {
                        0 => anatomy::Layer::Skeleton,
                        1 => anatomy::Layer::Muscles,
                        _ => anatomy::Layer::Both,
                    };
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let stop = stop_playback.clone();
            ui.on_anatomy_select_animation(move |index| {
                stop();
                {
                    let mut rt = rt.lock().unwrap();
                    let rig = &rt.rigs[rt.model];
                    if index < 0 || index as usize >= rig.animations.len() {
                        return;
                    }
                    let clip = &rig.animations[index as usize];
                    let time = anatomy_clip_time(rt.time, clip.duration, clip.r#loop);
                    rt.animation = Some(index as usize);
                    rt.time = time;
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let stop = stop_playback.clone();
            let request = request.clone();
            let playing = playing.clone();
            let play_gen = play_gen.clone();
            let w = w.clone();
            ui.on_anatomy_toggle_play(move || {
                if playing.load(Ordering::SeqCst) {
                    stop();
                    refresh();
                    return;
                }
                let start_time = {
                    let mut rt = rt.lock().unwrap();
                    if rt.animation.is_none() {
                        if rt.rigs[rt.model].animations.is_empty() {
                            return;
                        }
                        rt.animation = Some(0);
                        rt.time = 0.0;
                    }
                    let index = rt.animation.unwrap();
                    let clip = &rt.rigs[rt.model].animations[index];
                    if !clip.r#loop && rt.time >= clip.duration - 0.001 {
                        rt.time = 0.0;
                    }
                    rt.time
                };
                let rt = rt.clone();
                playing.store(true, Ordering::SeqCst);
                let generation = play_gen.fetch_add(1, Ordering::SeqCst) + 1;
                if let Some(ui) = w.upgrade() {
                    ui.set_anatomy_playing(true);
                }
                let request = request.clone();
                let playing = playing.clone();
                let play_gen = play_gen.clone();
                let weak_ui = w.clone();
                std::thread::spawn(move || {
                    let start = Instant::now();
                    while playing.load(Ordering::SeqCst)
                        && play_gen.load(Ordering::SeqCst) == generation
                    {
                        let mut state = rt.lock().unwrap();
                        if play_gen.load(Ordering::SeqCst) != generation {
                            break;
                        }
                        let Some(index) = state.animation else {
                            break;
                        };
                        let Some(clip) = state.rigs[state.model].animations.get(index) else {
                            break;
                        };
                        let duration = clip.duration.max(0.001);
                        let looping = clip.r#loop;
                        let raw = start_time + start.elapsed().as_secs_f32();
                        let t = anatomy_clip_time(raw, duration, looping);
                        let finished = !looping && raw >= duration;
                        state.time = t;
                        if let Some(req) = anatomy_request(&state) {
                            request(req);
                        }
                        drop(state);
                        let _ = weak_ui.upgrade_in_event_loop(move |ui| {
                            ui.set_anatomy_time(t);
                            ui.set_anatomy_duration(duration);
                            ui.set_anatomy_time_label(anatomy_time_label(t, duration).into());
                            if finished {
                                ui.set_anatomy_playing(false);
                            }
                        });
                        if finished {
                            playing.store(false, Ordering::SeqCst);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(33));
                    }
                });
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let stop = stop_playback.clone();
            ui.on_anatomy_set_time(move |time| {
                stop();
                {
                    let mut rt = rt.lock().unwrap();
                    if let Some(index) = rt.animation {
                        if let Some(clip) = rt.rigs[rt.model].animations.get(index) {
                            rt.time = anatomy_clip_time(time, clip.duration, clip.r#loop);
                        }
                    }
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let stop = stop_playback.clone();
            ui.on_anatomy_step_frame(move |delta| {
                stop();
                {
                    let mut rt = rt.lock().unwrap();
                    if let Some(index) = rt.animation {
                        if let Some(clip) = rt.rigs[rt.model].animations.get(index) {
                            let step = delta as f32 / ANATOMY_FPS;
                            rt.time = anatomy_clip_time(rt.time + step, clip.duration, clip.r#loop);
                        }
                    }
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_step_bone(move |delta| {
                {
                    let mut rt = rt.lock().unwrap();
                    let count = rt.rigs[rt.model].bones.len();
                    if count == 0 {
                        return;
                    }
                    let next = (rt.bone as i32 + delta).rem_euclid(count as i32) as usize;
                    rt.bone = next;
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_set_rotation(move |rx, ry, rz| {
                {
                    let mut rt = rt.lock().unwrap();
                    let rotation = [rx.round(), ry.round(), rz.round()];
                    let bone = rt.bone;
                    if let Some(slot) = rt.manual.rotations.get_mut(bone) {
                        *slot = rotation;
                    }
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let w = w.clone();
            ui.on_anatomy_reset_pose(move || {
                {
                    let mut rt = rt.lock().unwrap();
                    rt.manual = anatomy::Pose::for_rig(&rt.rigs[rt.model]);
                }
                refresh();
                if let Some(ui) = w.upgrade() {
                    set_status(&ui, "Поза сброшена");
                }
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            ui.on_anatomy_resize(move |width, height| {
                let viewport = [width.max(0) as u32, height.max(0) as u32];
                {
                    let mut rt = rt.lock().unwrap();
                    if rt.viewport == viewport {
                        return;
                    }
                    rt.viewport = viewport;
                }
                refresh();
            });
        }
        {
            let rt = runtime.clone();
            let refresh = refresh.clone();
            let w = w.clone();
            let last_frame = last_frame.clone();
            ui.on_anatomy_pick(move |nx, ny| {
                let picked = {
                    let mut rt = rt.lock().unwrap();
                    let picked = last_frame
                        .lock()
                        .unwrap()
                        .as_ref()
                        .filter(|(index, _)| *index == rt.model)
                        .and_then(|(_, f)| f.pick_viewport(nx, ny, rt.viewport));
                    if let Some(index) = picked {
                        rt.bone = index;
                    }
                    picked
                };
                if picked.is_some() {
                    refresh();
                    if let Some(ui) = w.upgrade() {
                        let name = {
                            let rt = rt.lock().unwrap();
                            rt.rigs[rt.model].bone_label(rt.bone)
                        };
                        set_status(&ui, format!("Выбрана кость: {name}"));
                    }
                }
            });
        }
        {
            let w = w.clone();
            let last_frame = last_frame.clone();
            ui.on_anatomy_copy_snapshot(move || {
                let Some(ui) = w.upgrade() else { return };
                let frame = last_frame
                    .lock()
                    .unwrap()
                    .as_ref()
                    .filter(|(index, _)| *index as i32 == ui.get_anatomy_model())
                    .map(|(_, f)| f.image.clone());
                let Some(img) = frame else {
                    set_status(&ui, "Кадр ещё не готов");
                    return;
                };
                match copy_rgba_to_clipboard(&ui, &img) {
                    Ok(()) => set_status(&ui, "Кадр анатомии скопирован в буфер"),
                    Err(e) => set_status(&ui, format!("Не удалось скопировать кадр: {e:#}")),
                }
            });
        }
        {
            let w = w.clone();
            let last_frame = last_frame.clone();
            ui.on_anatomy_save_snapshot(move || {
                let Some(ui) = w.upgrade() else { return };
                let frame = last_frame
                    .lock()
                    .unwrap()
                    .as_ref()
                    .filter(|(index, _)| *index as i32 == ui.get_anatomy_model())
                    .map(|(_, f)| f.image.clone());
                let Some(img) = frame else {
                    set_status(&ui, "Кадр ещё не готов");
                    return;
                };
                let Some(mut path) = rfd::FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .set_file_name("arronax-anatomy.png")
                    .save_file()
                else {
                    return;
                };
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                let mut bytes = Vec::new();
                let res = (|| -> anyhow::Result<()> {
                    image::DynamicImage::ImageRgba8(img)
                        .write_to(
                            &mut std::io::Cursor::new(&mut bytes),
                            image::ImageFormat::Png,
                        )
                        .context("Не удалось закодировать PNG")?;
                    save_image_file(&path, &bytes)
                })();
                match res {
                    Ok(()) => set_status(&ui, format!("Кадр сохранён: {}", path.display())),
                    Err(e) => set_status(&ui, format!("Не удалось сохранить кадр: {e:#}")),
                }
            });
        }
    }
}

const SKULL_SPECIES_LABELS: &[(&str, &str)] = &[
    ("african-wild-dog", "Африканская дикая собака"),
    ("alligator", "Аллигатор"),
    ("badger", "Барсук"),
    ("bat", "Летучая мышь"),
    ("boar", "Кабан"),
    ("cat", "Кошка"),
    ("cattle", "Корова"),
    ("cheetah", "Гепард"),
    ("deer", "Олень"),
    ("doberman", "Доберман"),
    ("eagle", "Орёл"),
    ("ferret", "Хорёк"),
    ("fox", "Лиса"),
    ("frog", "Лягушка"),
    ("german-shepherd", "Немецкая овчарка"),
    ("goat", "Коза"),
    ("grizzly", "Медведь гризли"),
    ("hare", "Заяц"),
    ("hawk", "Ястреб"),
    ("horse", "Лошадь"),
    ("husky", "Хаски"),
    ("hyena", "Гиена"),
    ("killer-whale", "Косатка"),
    ("labrador", "Лабрадор"),
    ("leopard", "Леопард"),
    ("lion", "Лев"),
    ("lizard", "Ящерица"),
    ("lynx", "Рысь"),
    ("opossum", "Опоссум"),
    ("pig", "Свинья"),
    ("polar-bear", "Белый медведь"),
    ("rabbit", "Кролик"),
    ("raccoon", "Енот"),
    ("rat", "Крыса"),
    ("raven", "Ворон"),
    ("reindeer", "Северный олень"),
    ("rhino", "Носорог"),
    ("river-otter", "Выдра"),
    ("sheep", "Овца"),
    ("skunk", "Скунс"),
    ("snake", "Змея"),
    ("squirrel", "Белка"),
    ("tiger", "Тигр"),
    ("wolf", "Волк"),
];

fn skull_species_label(tag: &str) -> String {
    SKULL_SPECIES_LABELS
        .iter()
        .find(|(id, _)| *id == tag)
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| {
            let mut chars = tag.replace('-', " ").chars().collect::<Vec<_>>();
            if let Some(first) = chars.first_mut() {
                *first = first.to_ascii_uppercase();
            }
            chars.into_iter().collect()
        })
}

struct SkullState {
    photos: Arc<Vec<skull::PhotoRecord>>,
    species_tags: Vec<String>,
    species: usize,
    models: Vec<skull::SkullModel>,
    model: usize,
    mesh: Option<Arc<skull::SkullMesh>>,
    rotation: [f32; 3],
    zoom: f32,
    search_generation: u64,
}

fn skull_state_labels(ui: &AppWindow, state: &SkullState) {
    let species = if state.species == 0 {
        "Все виды".to_string()
    } else {
        skull_species_label(&state.species_tags[state.species - 1])
    };
    ui.set_skull_species_label(species.into());
    if let Some(model) = state.models.get(state.model) {
        ui.set_skull_model_name(model.name.clone().into());
        ui.set_skull_model_has_origin(!model.origin.is_empty());
    } else {
        ui.set_skull_model_name("Модели не найдены".into());
        ui.set_skull_model_has_origin(false);
    }
    ui.set_skull_rx(state.rotation[0]);
    ui.set_skull_ry(state.rotation[1]);
    ui.set_skull_rz(state.rotation[2]);
}

fn setup_skull(ui: &AppWindow) {
    let photos = Arc::new(skull::load_photos());
    let species_tags = skull::species_tags(&photos);
    let models = skull::load_models();
    let dir = skull::models_dir();
    let mesh = models
        .first()
        .and_then(|model| dir.as_ref().map(|d| d.join(&model.file)))
        .and_then(|path| skull::load_obj(&path).ok())
        .map(Arc::new);
    let state = Arc::new(Mutex::new(SkullState {
        photos,
        species_tags,
        species: 0,
        models,
        model: 0,
        mesh,
        rotation: [0.0; 3],
        zoom: 1.0,
        search_generation: 0,
    }));
    ui.set_skull_photos(model(std::iter::empty::<SkullPhoto>()));
    ui.set_skull_row_count(0);
    {
        let st = state.lock().unwrap();
        skull_state_labels(ui, &st);
        if st.mesh.is_none() {
            ui.set_skull_message(
                "3D-модели черепов не найдены в assets/skull-search/models.".into(),
            );
        }
    }
    type SkullRenderArgs = (Arc<skull::SkullMesh>, [f32; 3], f32);
    type SkullRenderer = Arc<dyn Fn(Arc<skull::SkullMesh>, [f32; 3], f32) + Send + Sync>;
    let latest: Arc<Mutex<Option<SkullRenderArgs>>> = Arc::new(Mutex::new(None));
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let request: SkullRenderer = {
        let latest = latest.clone();
        Arc::new(move |mesh, rotation, zoom| {
            *latest.lock().unwrap() = Some((mesh, rotation, zoom));
            let _ = tx.try_send(());
        })
    };
    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            for () in rx {
                let Some((mesh, rotation, zoom)) = latest.lock().unwrap().take() else {
                    continue;
                };
                let img = skull::render_skull(&mesh, rotation, zoom, 360);
                if weak
                    .upgrade_in_event_loop(move |ui| ui.set_skull_frame(rgba_to_slint(&img)))
                    .is_err()
                {
                    break;
                }
            }
        });
    }
    let render = {
        let state = state.clone();
        let request = request.clone();
        move || {
            let st = state.lock().unwrap();
            if let Some(mesh) = st.mesh.clone() {
                request(mesh, st.rotation, st.zoom);
            }
        }
    };
    if let Ok(st) = state.lock() {
        if let Some(mesh) = st.mesh.clone() {
            request(mesh, st.rotation, st.zoom);
        }
    }
    {
        let state = state.clone();
        let render = render.clone();
        let w = ui.as_weak();
        ui.on_skull_orbit(move |dx, dy| {
            {
                let mut st = state.lock().unwrap();
                st.rotation[0] = (st.rotation[0] + dy * 0.15 + 180.0).rem_euclid(360.0) - 180.0;
                st.rotation[1] = (st.rotation[1] + dx * 0.15 + 180.0).rem_euclid(360.0) - 180.0;
            }
            if let Some(ui) = w.upgrade() {
                skull_state_labels(&ui, &state.lock().unwrap());
            }
            render();
        });
    }
    {
        let state = state.clone();
        let render = render.clone();
        ui.on_skull_zoom(move |delta| {
            {
                let mut st = state.lock().unwrap();
                st.zoom = (st.zoom + delta).clamp(0.5, 1.5);
            }
            render();
        });
    }
    {
        let state = state.clone();
        let render = render.clone();
        let w = ui.as_weak();
        ui.on_skull_reset(move || {
            {
                let mut st = state.lock().unwrap();
                st.rotation = [0.0; 3];
                st.zoom = 1.0;
            }
            if let Some(ui) = w.upgrade() {
                skull_state_labels(&ui, &state.lock().unwrap());
            }
            render();
        });
    }
    {
        let state = state.clone();
        let render = render.clone();
        let w = ui.as_weak();
        ui.on_skull_set_rotation(move |rx, ry, rz| {
            {
                let mut st = state.lock().unwrap();
                st.rotation = [rx.round(), ry.round(), rz.round()];
            }
            if let Some(ui) = w.upgrade() {
                skull_state_labels(&ui, &state.lock().unwrap());
            }
            render();
        });
    }
    {
        let state = state.clone();
        let w = ui.as_weak();
        ui.on_skull_step_species(move |delta| {
            let Some(ui) = w.upgrade() else { return };
            let mut st = state.lock().unwrap();
            let count = st.species_tags.len() + 1;
            st.species = (st.species as i32 + delta).rem_euclid(count as i32) as usize;
            skull_state_labels(&ui, &st);
        });
    }
    {
        let state = state.clone();
        let w = ui.as_weak();
        ui.on_skull_select_species_tag(move |tag| {
            let Some(ui) = w.upgrade() else { return };
            let mut st = state.lock().unwrap();
            let wanted = tag.to_string();
            st.species = if wanted == "dog" {
                // В разметке x6ud собаки — отдельные породы и африканская дикая собака.
                st.species_tags
                    .iter()
                    .position(|t| {
                        matches!(
                            t.as_str(),
                            "doberman" | "german-shepherd" | "labrador" | "husky"
                        )
                    })
                    .map(|i| i + 1)
                    .unwrap_or(0)
            } else {
                st.species_tags
                    .iter()
                    .position(|t| *t == wanted)
                    .map(|i| i + 1)
                    .unwrap_or(0)
            };
            skull_state_labels(&ui, &st);
        });
    }
    {
        let state = state.clone();
        let render = render.clone();
        let w = ui.as_weak();
        ui.on_skull_step_model(move |delta| {
            let Some(ui) = w.upgrade() else { return };
            let (model_index, mesh) = {
                let mut st = state.lock().unwrap();
                if st.models.is_empty() {
                    return;
                }
                let count = st.models.len() as i32;
                st.model = (st.model as i32 + delta).rem_euclid(count) as usize;
                let model = st.models[st.model].clone();
                drop(st);
                let mesh = skull::models_dir()
                    .map(|dir| dir.join(&model.file))
                    .and_then(|path| skull::load_obj(&path).ok())
                    .map(Arc::new);
                let mut st = state.lock().unwrap();
                st.mesh = mesh.clone();
                (st.model, mesh)
            };
            {
                let st = state.lock().unwrap();
                skull_state_labels(&ui, &st);
            }
            if mesh.is_some() {
                let _ = model_index;
                render();
                set_status(&ui, "Череп загружен — поверните его мышью или ползунками");
            } else {
                ui.set_skull_message("Не удалось загрузить OBJ-модель черепа.".into());
            }
        });
    }
    {
        let state = state.clone();
        let w = ui.as_weak();
        ui.on_skull_open_model_origin(move || {
            let Some(ui) = w.upgrade() else { return };
            let origin = {
                let st = state.lock().unwrap();
                st.models
                    .get(st.model)
                    .map(|m| m.origin.clone())
                    .unwrap_or_default()
            };
            if let Err(e) = open_external_url(&origin) {
                set_status(&ui, format!("Не удалось открыть ссылку автора: {e:#}"));
            }
        });
    }
    {
        let state = state.clone();
        let w = ui.as_weak();
        ui.on_skull_search(move || {
            let Some(ui) = w.upgrade() else { return };
            if ui.get_skull_searching() {
                return;
            }
            let (generation, matches, photos, rotation) = {
                let mut st = state.lock().unwrap();
                st.search_generation = st.search_generation.wrapping_add(1);
                let rotation = st.rotation;
                let species_tag = if st.species == 0 {
                    None
                } else {
                    st.species_tags.get(st.species - 1).cloned()
                };
                let matches = skull::search(&st.photos, species_tag.as_deref(), rotation);
                (
                    st.search_generation,
                    matches,
                    st.photos.clone(),
                    rotation,
                )
            };
            let _ = rotation;
            ui.set_skull_searching(true);
            ui.set_skull_message(format!("Подбираем фото по ракурсу… ({} кандидатов)", matches.len()).into());
            ui.set_skull_photos(model(std::iter::empty::<SkullPhoto>()));
            ui.set_skull_row_count(0);
            let weak = w.clone();
            let state_bg = state.clone();
            std::thread::spawn(move || {
                type Item = (String, String, String, String, image::RgbaImage);
                let items: Vec<Item> = std::thread::scope(|scope| {
                    let handles: Vec<_> = matches
                        .into_iter()
                        .map(|m| {
                            let photos = photos.clone();
                            scope.spawn(move || -> Option<Item> {
                                let record = &photos[m.index];
                                let bytes = search::download_bytes(&record.url, 16 * 1024 * 1024, 12)
                                    .ok()?;
                                let img = image::load_from_memory(&bytes).ok()?;
                                let sx = img.width() as f32 / record.w.max(1.0);
                                let sy = img.height() as f32 / record.h.max(1.0);
                                let size = record.cs.max(1.0);
                                let x = (record.cx * sx).clamp(0.0, img.width() as f32 - 1.0) as u32;
                                let y = (record.cy * sy).clamp(0.0, img.height() as f32 - 1.0) as u32;
                                let w = (size * sx).round().max(16.0) as u32;
                                let h = (size * sy).round().max(16.0) as u32;
                                let w = w.min(img.width().saturating_sub(x)).max(1);
                                let h = h.min(img.height().saturating_sub(y)).max(1);
                                let cropped = img.crop_imm(x, y, w, h).to_rgba8();
                                let thumb = if cropped.width() > 220 || cropped.height() > 220 {
                                    image::DynamicImage::ImageRgba8(cropped)
                                        .thumbnail(220, 220)
                                        .into_rgba8()
                                } else {
                                    cropped
                                };
                                let title = match skull::flickr_id(&record.url) {
                                    Some(id) => format!("Фото Flickr #{id}"),
                                    None => "Фотография из открытого каталога".to_string(),
                                };
                                let link = match skull::flickr_id(&record.url) {
                                    Some(id) => {
                                        format!("https://www.flickr.com/photo.gne?id={id}")
                                    }
                                    None => record.src.clone().unwrap_or_default(),
                                };
                                let author = record
                                    .au
                                    .clone()
                                    .unwrap_or_else(|| "Flickr · права у автора".to_string());
                                Some((title, author, link, record.url.clone(), thumb))
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .filter_map(|h| h.join().ok().flatten())
                        .collect()
                });
                if items.is_empty() {
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(ui) = weak.upgrade() else { return };
                        let current = state_bg.lock().unwrap().search_generation == generation;
                        if !current {
                            return;
                        }
                        ui.set_skull_searching(false);
                        let msg = "Не удалось загрузить фотографии — проверьте интернет и повторите поиск.";
                        ui.set_skull_message(msg.into());
                        set_status(&ui, msg);
                    });
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let total = {
                        let st = state_bg.lock().unwrap();
                        if st.search_generation != generation {
                            return;
                        }
                        st.photos.len()
                    };
                    let photos: Vec<SkullPhoto> = items
                        .into_iter()
                        .map(|(title, author, link, image_url, img)| SkullPhoto {
                            title: title.into(),
                            author: author.into(),
                            link: link.into(),
                            image_url: image_url.into(),
                            photo: rgba_to_slint(&img),
                        })
                        .collect();
                    let shown = photos.len();
                    ui.set_skull_searching(false);
                    let rows = shown.div_ceil(4) as i32;
                    ui.set_skull_photos(model(photos.into_iter()));
                    ui.set_skull_row_count(rows);
                    let msg = format!(
                        "Показано {shown} фото, ближайших по ракурсу (всего в базе {total} размеченных фото)."
                    );
                    ui.set_skull_message(msg.clone().into());
                    set_status(&ui, msg);
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        ui.on_skull_open_photo(move |image_url, link, title| {
            let Some(ui) = w.upgrade() else { return };
            let url = image_url.to_string();
            if !(url.starts_with("https://") || url.starts_with("http://")) {
                ui.set_skull_message("У этой фотографии нет ссылки на полный размер.".into());
                return;
            }
            ui.set_skull_viewer_title(title);
            ui.set_skull_viewer_link(link);
            ui.set_skull_viewer_message("".into());
            ui.set_skull_viewer_loading(true);
            ui.set_skull_viewer_image(Image::default());
            ui.set_skull_viewer_open(true);
            let weak = w.clone();
            std::thread::spawn(move || {
                let res: anyhow::Result<image::RgbaImage> = (|| {
                    let bytes = search::download_bytes(&url, 24 * 1024 * 1024, 15)?;
                    let img = image::load_from_memory(&bytes)
                        .context("Не удалось декодировать фотографию")?;
                    let rgba = img.into_rgba8();
                    if rgba.width() > 1600 || rgba.height() > 1600 {
                        Ok(image::DynamicImage::ImageRgba8(rgba)
                            .thumbnail(1600, 1600)
                            .into_rgba8())
                    } else {
                        Ok(rgba)
                    }
                })();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    if !ui.get_skull_viewer_open() {
                        return;
                    }
                    ui.set_skull_viewer_loading(false);
                    match res {
                        Ok(img) => ui.set_skull_viewer_image(rgba_to_slint(&img)),
                        Err(e) => ui.set_skull_viewer_message(
                            format!("Не удалось загрузить фото в полном размере: {e:#}").into(),
                        ),
                    }
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        ui.on_skull_close_viewer(move || {
            if let Some(ui) = w.upgrade() {
                ui.set_skull_viewer_open(false);
                ui.set_skull_viewer_image(Image::default());
                ui.set_skull_viewer_loading(false);
                ui.set_skull_viewer_message("".into());
            }
        });
    }
}

impl From<SphereSettings> for sphere::SphereParams {
    fn from(settings: SphereSettings) -> Self {
        let studio_color = |hex: &str| Rgb::from_hex(hex).unwrap_or(Rgb::new(255, 255, 255));
        Self {
            size: settings.size,
            neutral: settings.neutral,
            material: settings.material,
            base: Rgb::from_hex(&settings.base).unwrap_or(Rgb::new(217, 142, 113)),
            lights: [settings.key, settings.fill, settings.rim].map(|light| sphere::Light {
                color: studio_color(&light.hex),
                enabled: light.enabled,
                intensity: light.intensity / 100.0,
                azimuth: light.azimuth,
                elevation: light.elevation,
            }),
            reflection: studio_color(&settings.reflection),
            roughness: settings.roughness,
        }
    }
}

fn model<T: Clone + 'static>(rows: impl Iterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows.collect::<Vec<_>>()))
}

fn swatch(c: Rgb) -> Swatch {
    let (hue, sat, _) = c.to_hsv();
    Swatch {
        hex: c.to_hex().into(),
        color: c.to_slint(),
        hue,
        sat,
        ..Default::default()
    }
}

fn rgb(s: &Swatch) -> Rgb {
    Rgb::new(s.color.red(), s.color.green(), s.color.blue())
}

fn row(name: &str, colors: Vec<Rgb>) -> PaletteRow {
    PaletteRow {
        name: name.into(),
        colors: model(colors.into_iter().map(swatch)),
    }
}

fn rows(list: &[PaletteData]) -> ModelRc<PaletteRow> {
    model(
        list.iter()
            .map(|p| row(&p.name, p.rgb().into_iter().take(MAX_COLORS).collect())),
    )
}

/// Координаты маркеров комплекта в системе viewbox 360×360 (центр 180,180).
fn scheme_paths(colors: &[Swatch]) -> (String, String) {
    let pts: Vec<(f32, f32)> = colors
        .iter()
        .map(|s| {
            let (sin, cos) = s.hue.to_radians().sin_cos();
            (180. + cos * s.sat * 180., 180. + sin * s.sat * 180.)
        })
        .collect();
    let spokes = pts
        .iter()
        .map(|(x, y)| format!("M 180 180 L {x:.1} {y:.1}"))
        .collect::<Vec<_>>()
        .join(" ");
    let link = if pts.len() >= 2 {
        let mut path = format!("M {:.1} {:.1}", pts[0].0, pts[0].1);
        for (x, y) in &pts[1..] {
            path.push_str(&format!(" L {x:.1} {y:.1}"));
        }
        path.push_str(" Z");
        path
    } else {
        String::new()
    };
    (link, spokes)
}

fn update_scheme(ui: &AppWindow) {
    let index = ui.get_scheme().clamp(0, HARMONIES.len() as i32 - 1) as usize;
    let colors = ui
        .get_harmonies()
        .row_data(index)
        .map(|r| r.colors)
        .unwrap_or_default();
    let list: Vec<Swatch> = colors.iter().collect();
    let (link, spokes) = scheme_paths(&list);
    ui.set_scheme_colors(colors);
    ui.set_scheme_link_path(link.into());
    ui.set_scheme_spoke_path(spokes.into());
}

fn set_hsv(ui: &AppWindow, h: f32, s: f32, v: f32) {
    // Не переводим координаты обратно из 8-битного RGB при движении мыши.
    ui.set_hue(h);
    ui.set_sat(s);
    ui.set_val(v);
    let c = Rgb::from_hsv(h, s, v);
    ui.set_current_color(c.to_slint());
    ui.set_hex_text(c.to_hex().into());
    set_status(ui, format!("Выбран цвет {}", ui.get_hex_text()));
    ui.set_rgb_text(format!("{}, {}, {}", c.r, c.g, c.b).into());
    let (_, sat, l) = c.to_hsl();
    ui.set_hsl_text(format!("{:.1}°, {:.1}%, {:.1}%", h, sat * 100., l * 100.).into());
    ui.set_harmonies(model(
        HARMONIES
            .iter()
            .map(|&(name, kind)| row(name, color::harmony(c, kind))),
    ));
    update_scheme(ui);
}

fn select(ui: &AppWindow, c: Rgb) {
    let (h, s, v) = c.to_hsv();
    set_hsv(ui, h, s, v);
}

fn set_status(ui: &AppWindow, text: impl Into<slint::SharedString>) {
    ui.set_status(text.into());
}

static COPY_GENERATION: AtomicU64 = AtomicU64::new(0);

fn next_copy_generation() -> u64 {
    COPY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

fn copy_text(text: &str) -> anyhow::Result<()> {
    let mut board = arboard::Clipboard::new().context("буфер обмена недоступен")?;
    board
        .set_text(text)
        .context("Не удалось записать текст в буфер обмена")
}

/// Декодирование изображения с ограничением памяти/размера (В11).
fn decode_image_limited(
    bytes: &[u8],
    error_context: &'static str,
) -> anyhow::Result<image::DynamicImage> {
    anyhow::ensure!(
        bytes.len() <= 64 * 1024 * 1024,
        "Файл изображения слишком большой (лимит 64 МБ)"
    );
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12000);
    limits.max_image_height = Some(12000);
    limits.max_alloc = Some(384 * 1024 * 1024);
    let reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    let mut reader = reader
        .with_guessed_format()
        .map_err(|e| anyhow::anyhow!("{error_context}: {e}"))?;
    reader.limits(limits);
    reader
        .decode()
        .map_err(|e| anyhow::anyhow!("{error_context}: {e}"))
}

/// Сохраняет изображение в формате, соответствующем расширению (при необходимости
/// конвертирует), проверяя декодируемость, и атомарно заменяет файл (В12).
fn save_image_file(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    let img = decode_image_limited(bytes, "Не удалось распознать изображение")?;
    let source_format = image::guess_format(bytes)?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| "jpg".into());
    let target_format = match ext.as_str() {
        "jpg" | "jpeg" => image::ImageFormat::Jpeg,
        "png" => image::ImageFormat::Png,
        "webp" => image::ImageFormat::WebP,
        "bmp" => image::ImageFormat::Bmp,
        "gif" => image::ImageFormat::Gif,
        _ => anyhow::bail!("Формат .{ext} не поддерживается — выберите PNG, JPEG, WebP или BMP"),
    };
    let same_format = source_format == target_format
        || (matches!(source_format, image::ImageFormat::Jpeg)
            && matches!(target_format, image::ImageFormat::Jpeg));
    let to_write: Vec<u8> = if same_format {
        bytes.to_vec()
    } else if target_format == image::ImageFormat::Jpeg {
        let mut out = Vec::new();
        let rgb = img.to_rgb8();
        let (w, h) = rgb.dimensions();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
            .context("Не удалось преобразовать изображение в JPEG")?;
        out
    } else if target_format == image::ImageFormat::Gif {
        anyhow::bail!("Сохранение в GIF не поддерживается — выберите PNG или JPEG");
    } else {
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), target_format)
            .context("Не удалось преобразовать формат изображения")?;
        out
    };
    palette::atomic_write(path, &to_write)
        .with_context(|| format!("Не удалось записать {}", path.display()))
}

fn unique_name(base: &str, saved: &[PaletteData]) -> String {
    let base = base.trim();
    if !base.is_empty() && !saved.iter().any(|p| p.name == base) {
        return base.to_owned();
    }
    let base = if base.is_empty() {
        "Моя палитра"
    } else {
        base
    };
    let mut n = 1;
    while saved.iter().any(|p| p.name == format!("{base} {n}")) {
        n += 1;
    }
    format!("{base} {n}")
}

fn edit_library(
    ui: &AppWindow,
    change: impl FnOnce(&mut Vec<PaletteData>) -> anyhow::Result<String>,
) {
    let path = palette::palettes_path();
    let result = palette::acquire_library_lock(&path).and_then(|_lock| {
        let mut items = palette::load_saved(&path)?;
        let message = change(&mut items)?;
        palette::save_all(&path, &items)?;
        ui.set_saved(rows(&items));
        Ok(message)
    });
    set_status(
        ui,
        result.unwrap_or_else(|e| format!("Не удалось изменить сохранённые палитры: {e}")),
    );
}

fn append_colors(current: &mut Vec<Rgb>, additions: &[Rgb]) -> Result<(), &'static str> {
    let mut new = Vec::new();
    for &c in additions {
        if !current.contains(&c) && !new.contains(&c) {
            new.push(c);
        }
    }
    if new.is_empty() {
        return Err("Эти цвета уже есть в палитре");
    }
    if current.len() + new.len() > MAX_COLORS {
        return Err("Лимит 8 цветов. Ничего не добавлено. Освободите место в «Кругах».");
    }
    current.extend(new);
    Ok(())
}

fn set_working(ui: &AppWindow, colors: Vec<Rgb>, undo: bool) {
    let old = ui.get_palette();
    if old.iter().map(|s| rgb(&s)).eq(colors.iter().copied()) {
        return;
    }
    ui.set_previous_palette(if undo { ModelRc::default() } else { old });
    ui.set_can_undo(!undo);
    let prefs = preferences(ui);
    if !prefs.required.is_some_and(|c| colors.contains(&c)) {
        ui.set_required_hex("".into());
    }
    if !prefs.accent.is_some_and(|c| colors.contains(&c)) || colors.len() < 2 {
        ui.set_accent_hex("".into());
    }
    ui.set_palette(model(colors.into_iter().map(swatch)));
    ui.invoke_invalidate_search();
}

fn show_extracted(ui: &AppWindow, colors: Vec<extract::Dominant>, requested: usize) {
    let count = colors.len();
    ui.set_extracted(model(colors.into_iter().map(|c| Swatch {
        fraction: c.share,
        share: if c.share > 0. && c.share < 0.0005 {
            "< 0,1 %".into()
        } else {
            format!("{:.1} %", c.share * 100.).replace('.', ",").into()
        },
        ..swatch(c.color)
    })));
    if count < requested {
        set_status(
            ui,
            format!(
                "В изображении нашлось {count} различных цветов из запрошенных {requested}. Близкие оттенки объединены."
            ),
        );
    } else {
        set_status(
            ui,
            format!("Цветов в изображении: {count}. Близкие оттенки объединены."),
        );
    }
}

type Analysis = (image::RgbaImage, Vec<[f32; 3]>, Vec<extract::Dominant>);

/// Общий разбор изображения для файла, перетаскивания и буфера обмена.
fn analyze_image(img: &image::DynamicImage, k: usize) -> anyhow::Result<Analysis> {
    let samples = extract::sample(img);
    anyhow::ensure!(!samples.is_empty(), "Нет видимых пикселей");
    let colors = extract::extract_colors(&samples, k);
    let preview = if img.width() > 1100 || img.height() > 900 {
        img.thumbnail(1100, 900).to_rgba8()
    } else {
        img.to_rgba8()
    };
    Ok((preview, samples, colors))
}

/// Собирает RGBA-изображение из данных буфера обмена, отклоняя пустые и битые данные.
fn image_from_rgba(
    width: usize,
    height: usize,
    bytes: Vec<u8>,
) -> anyhow::Result<image::RgbaImage> {
    anyhow::ensure!(width > 0 && height > 0, "Пустое изображение");
    anyhow::ensure!(
        width.checked_mul(height).and_then(|n| n.checked_mul(4)) == Some(bytes.len()),
        "Неверный размер данных изображения"
    );
    image::RgbaImage::from_raw(width as u32, height as u32, bytes)
        .ok_or_else(|| anyhow::anyhow!("Не удалось разобрать изображение"))
}

fn clipboard_image() -> anyhow::Result<image::RgbaImage> {
    let mut board = arboard::Clipboard::new().context("буфер обмена недоступен")?;
    let data = board.get_image().map_err(|e| match e {
        arboard::Error::ContentNotAvailable => {
            anyhow::anyhow!("в буфере обмена нет изображения")
        }
        other => anyhow::anyhow!("не удалось прочитать изображение ({other})"),
    })?;
    image_from_rgba(data.width, data.height, data.bytes.into_owned())
}

fn install_samples(ui: &AppWindow, samples: Vec<[f32; 3]>) {
    let weak = ui.as_weak();
    ui.on_recalculate(move |count| {
        if let Some(ui) = weak.upgrade() {
            show_extracted(
                &ui,
                extract::extract_colors(&samples, count as usize),
                count as usize,
            );
        }
    });
}

// Slint передаёт доли видимого изображения без полей. Конец прямоугольника не входит в область.
fn pixel_bounds(area: &Region, (w, h): (u32, u32)) -> (u32, u32, u32, u32) {
    let axis = |a: f32, b: f32, n: u32| {
        let start = ((a.min(b) * n as f32).floor() as u32).min(n - 1);
        let end = ((a.max(b) * n as f32).ceil() as u32).clamp(start + 1, n);
        (start, end - start)
    };
    let (x, width) = axis(area.x1, area.x2, w);
    let (y, height) = axis(area.y1, area.y2, h);
    (x, y, width, height)
}

/// Мгновенно берёт цвет пикселя под точкой пипетки; прозрачный пиксель — None.
fn pick_pixel_hex(img: &image::DynamicImage, area: &Region) -> Option<String> {
    let (x, y, _, _) = pixel_bounds(area, img.dimensions());
    let [r, g, b, a] = img.get_pixel(x, y).0;
    (a >= 128).then(|| Rgb::new(r, g, b).to_hex())
}

fn setup_photo_tools(ui: &AppWindow, img: image::DynamicImage) {
    let weak = ui.as_weak();
    let img = Arc::new(img);
    ui.on_inspect_photo(move |area, pick| {
        let Some(ui) = weak.upgrade() else { return };
        if ui.get_loading() {
            return;
        }
        let (x, y, w, h) = pixel_bounds(&area, img.dimensions());
        if pick {
            match pick_pixel_hex(&img, &area) {
                Some(hex) => {
                    set_status(&ui, format!("Пипетка · {hex}"));
                    ui.set_sample_hex(hex.into());
                }
                None => {
                    ui.set_sample_hex("".into());
                    set_status(&ui, "Прозрачный пиксель. Выберите другой.");
                }
            }
            return;
        }
        let img = img.clone();
        let weak = ui.as_weak();
        let k = ui.get_count() as usize;
        ui.set_loading(true);
        std::thread::spawn(move || {
            let samples = extract::sample(&*img.view(x, y, w, h));
            let colors = extract::extract_colors(&samples, k);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                ui.set_loading(false);
                if samples.is_empty() {
                    set_status(
                        &ui,
                        "В выделении нет видимых пикселей. Область не изменена.",
                    );
                    return;
                }
                ui.set_region(if (x, y, w, h) == (0, 0, img.width(), img.height()) {
                    Region::default()
                } else {
                    area
                });
                show_extracted(&ui, colors, k);
                install_samples(&ui, samples);
            });
        });
    });
}

fn start_image_analysis(
    ui: &AppWindow,
    name: String,
    work: impl FnOnce() -> anyhow::Result<image::DynamicImage> + Send + 'static,
    error_prefix: &'static str,
) {
    if ui.get_loading() {
        set_status(
            ui,
            "Идёт обработка изображения — дождитесь завершения или повторите после.",
        );
        return;
    }
    ui.set_page(2);
    ui.set_loading(true);
    set_status(ui, "Читаем изображение…");
    let k = ui.get_count() as usize;
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let decoded = work().and_then(|img| analyze_image(&img, k).map(|result| (img, result)));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_loading(false);
            match decoded {
                Ok((img, (preview, samples, colors))) => {
                    ui.set_photo_name(name.into());
                    ui.set_photo(rgba_to_slint(&preview));
                    ui.set_region(Region::default());
                    ui.set_sample_hex("".into());
                    show_extracted(&ui, colors, k);
                    install_samples(&ui, samples);
                    setup_photo_tools(&ui, img);
                }
                Err(e) => {
                    // Н4: ошибка нового файла не уничтожает предыдущий результат.
                    let suffix = if ui.get_photo_name().is_empty() {
                        " Выберите другое изображение."
                    } else {
                        " Предыдущее изображение сохранено."
                    };
                    set_status(&ui, format!("{error_prefix}{e}{suffix}"));
                }
            }
        });
    });
}

fn open_image(ui: &AppWindow, path: PathBuf) {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    start_image_analysis(
        ui,
        name,
        move || {
            let meta = std::fs::metadata(&path).context("Не удалось получить размер файла")?;
            anyhow::ensure!(
                meta.len() <= 64 * 1024 * 1024,
                "Файл слишком большой (лимит 64 МБ)"
            );
            let bytes = std::fs::read(&path).context("Не удалось прочитать файл")?;
            decode_image_limited(
                &bytes,
                "Не удалось декодировать изображение (поддерживаются PNG, JPEG, WebP, GIF, BMP)",
            )
        },
        "Не удалось открыть изображение: ",
    );
}

#[cfg(windows)]
enum PasteAttempt {
    Started,
    NoImage(String),
    Unavailable,
}

#[cfg(windows)]
fn paste_from_windows_clipboard(ui: &AppWindow) -> PasteAttempt {
    use dropdata::DropContent;
    let Some((content, _source_url)) = drop_target::read_clipboard() else {
        return PasteAttempt::Unavailable;
    };
    match content {
        DropContent::Files(files) => {
            if let Some(first) = files.first() {
                open_image(ui, PathBuf::from(first));
                PasteAttempt::Started
            } else {
                PasteAttempt::NoImage("CF_HDROP без файлов".into())
            }
        }
        DropContent::Bytes(bytes) => {
            start_image_analysis(
                ui,
                "Из буфера обмена".into(),
                move || {
                    decode_image_limited(
                        &bytes,
                        "Не удалось распознать изображение (поддерживаются PNG, JPEG, WebP, GIF, BMP)",
                    )
                },
                "Не удалось открыть изображение из буфера: ",
            );
            PasteAttempt::Started
        }
        DropContent::Url(url) => {
            if url.to_ascii_lowercase().starts_with("file://") {
                if let Some(path) = dropdata::file_url_to_path(&url) {
                    open_image(ui, PathBuf::from(path));
                    PasteAttempt::Started
                } else {
                    PasteAttempt::NoImage("не удалось разобрать путь file://".into())
                }
            } else {
                start_image_analysis(
                    ui,
                    "Из буфера обмена".into(),
                    move || {
                        let data = fetch_image_bytes(&url)?;
                        decode_image_limited(&data, "По ссылке не найдено изображение")
                    },
                    "Не удалось открыть изображение из буфера: ",
                );
                PasteAttempt::Started
            }
        }
        DropContent::Unsupported(detail) => PasteAttempt::NoImage(detail),
    }
}

fn log_clipboard_failure(detail: &str) {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        let dir = PathBuf::from(dir).join("ArronaxColour");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("clipboard.log"), detail);
    }
}

fn paste_image(ui: &AppWindow) {
    if ui.get_loading() {
        return;
    }
    #[cfg(windows)]
    match paste_from_windows_clipboard(ui) {
        PasteAttempt::Started => return,
        PasteAttempt::Unavailable => {}
        PasteAttempt::NoImage(detail) => {
            // Запасной путь для CF_BITMAP/экзотических форматов, которые умеет arboard.
            if let Ok(img) = clipboard_image() {
                start_image_analysis(
                    ui,
                    "Из буфера обмена".into(),
                    move || Ok(image::DynamicImage::ImageRgba8(img)),
                    "Не удалось открыть изображение из буфера: ",
                );
                return;
            }
            log_clipboard_failure(&detail);
            let reason = if detail == "буфер пуст" {
                "буфер пуст".to_string()
            } else {
                format!("найдено: {detail}")
            };
            set_status(
                ui,
                format!(
                    "В буфере обмена нет изображения или файла-картинки ({reason}). Скопируйте картинку или файл-картинку и нажмите Ctrl+V."
                ),
            );
            return;
        }
    }
    match clipboard_image() {
        Ok(img) => start_image_analysis(
            ui,
            "Из буфера обмена".into(),
            move || Ok(image::DynamicImage::ImageRgba8(img)),
            "Не удалось открыть изображение из буфера: ",
        ),
        Err(e) => {
            log_clipboard_failure(&e.to_string());
            set_status(
                ui,
                format!("Не удалось вставить: {e}. Скопируйте картинку и нажмите Ctrl+V."),
            );
        }
    }
}

fn is_image_path(path: &str) -> bool {
    dropdata::is_image_file(path)
}

fn fetch_image_bytes(url: &str) -> anyhow::Result<Vec<u8>> {
    if let Some(bytes) = dropdata::decode_data_uri(url) {
        return Ok(bytes);
    }
    let lower = url.to_ascii_lowercase();
    if lower.starts_with("file://") {
        let path = dropdata::file_url_to_path(url).context("Неверный путь file://")?;
        return std::fs::read(path).context("Не удалось прочитать файл");
    }
    anyhow::ensure!(
        lower.starts_with("http://") || lower.starts_with("https://"),
        "Поддерживаются только ссылки http(s) и file"
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(false)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Arronax-Colour")
        .build()
        .into();
    let r = agent
        .get(url)
        .call()
        .map_err(|_| anyhow::anyhow!("нет связи с сайтом изображения"))?;
    let status = r.status().as_u16();
    anyhow::ensure!(status == 200, "сайт вернул ошибку {status}");
    let mut data = Vec::new();
    r.into_body()
        .into_reader()
        .take(64 * 1024 * 1024 + 1)
        .read_to_end(&mut data)
        .context("загрузка прервалась")?;
    anyhow::ensure!(
        !data.is_empty() && data.len() <= 64 * 1024 * 1024,
        "недопустимый размер изображения"
    );
    Ok(data)
}

fn handle_drop(ui: &AppWindow, content: dropdata::DropContent) {
    use dropdata::DropContent;
    ui.set_dragging(false);
    match content {
        DropContent::Files(files) => {
            let Some(first) = files.first() else { return };
            let chosen = files
                .iter()
                .find(|p| is_image_path(p))
                .unwrap_or(first)
                .clone();
            if !is_image_path(&chosen) {
                let name = std::path::Path::new(&chosen)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or(chosen);
                set_status(
                    ui,
                    format!(
                        "Файл «{name}» не является изображением (нужен PNG, JPEG, WebP, GIF или BMP)"
                    ),
                );
                return;
            }
            open_image(ui, PathBuf::from(chosen));
        }
        DropContent::Bytes(bytes) => start_image_analysis(
            ui,
            "Перетащенное изображение".into(),
            move || image::load_from_memory(&bytes).context("Не удалось распознать изображение"),
            "Не удалось открыть изображение: ",
        ),
        DropContent::Url(url) => {
            if url.to_ascii_lowercase().starts_with("file://") {
                match dropdata::file_url_to_path(&url) {
                    Some(path) => open_image(ui, PathBuf::from(path)),
                    None => set_status(ui, "Не удалось разобрать путь к файлу из ссылки"),
                }
            } else {
                start_image_analysis(
                    ui,
                    "Из браузера".into(),
                    move || {
                        let data = fetch_image_bytes(&url)?;
                        decode_image_limited(&data, "По ссылке не найдено изображение")
                    },
                    "Не удалось загрузить изображение: ",
                );
            }
        }
        DropContent::Unsupported(formats) => {
            let detail = if formats.trim().is_empty() {
                "неизвестный формат".to_string()
            } else {
                formats
            };
            set_status(
                ui,
                format!(
                    "Не удалось принять перетаскивание ({detail}). Перетащите картинку или файл, либо нажмите Ctrl+V."
                ),
            );
        }
    }
}

struct RefResult {
    hit: search::SearchHit,
    thumb: image::RgbaImage,
    object_unknown: bool,
    /// Оригинальные байты для референсов, вставленных из буфера вручную.
    bytes: Option<Vec<u8>>,
}

const MAX_SEARCH_RESULTS: usize = 60;

fn color_mode(ui: &AppWindow) -> search::ColorMode {
    if ui.get_object_colors() {
        search::ColorMode::Object
    } else {
        search::ColorMode::Scene
    }
}

#[derive(Default)]
struct SearchRuntimeState {
    cancel: bool,
    generation: u64,
    stage: String,
    done: usize,
    total: usize,
    started: Option<Instant>,
}

#[derive(Clone)]
struct SearchSession {
    prefs: search::Preferences,
    colors: Vec<Rgb>,
    mode: search::ColorMode,
    keywords: String,
    tags: Vec<String>,
    min_score: u8,
    theme_index: usize,
    source: i32,
    token_version: u64,
    theme_label: String,
    provider: String,
    note: Option<String>,
    cursor: Option<search::SearchCursor>,
}

fn preferences(ui: &AppWindow) -> search::Preferences {
    search::Preferences {
        required: Rgb::from_hex(&ui.get_required_hex()),
        accent: Rgb::from_hex(&ui.get_accent_hex()),
        balance: ui.get_balance(),
    }
}

fn search_threshold(ui: &AppWindow) -> u8 {
    ui.get_search_threshold().clamp(0, 95) as u8
}

fn effective_keywords(keywords: &str, tags: &[String]) -> String {
    let words = search::normalize_keywords(keywords);
    if tags.is_empty() {
        words
    } else if words.is_empty() {
        tags.join(" ")
    } else {
        format!("{words} {}", tags.join(" "))
    }
}

fn tags_path() -> PathBuf {
    palette::data_dir().join("search-tags.txt")
}

fn load_saved_tags() -> Vec<String> {
    std::fs::read_to_string(tags_path())
        .map(|text| {
            let mut tags = search::parse_tags(&text);
            tags.truncate(16);
            tags
        })
        .unwrap_or_default()
}

fn remember_tags(ui: &AppWindow, text: &str) {
    let mut saved = load_saved_tags();
    for tag in search::parse_tags(text) {
        if !saved.contains(&tag) && saved.len() < 16 {
            saved.push(tag);
        }
    }
    let path = tags_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&path, saved.join("\n")) {
        set_status(ui, format!("Не удалось сохранить теги: {e}"));
        return;
    }
    let list = model(saved.into_iter().map(Into::into));
    ui.set_saved_tags(list);
}

fn runtime_is_current(runtime: &Arc<Mutex<SearchRuntimeState>>, generation: u64) -> bool {
    let rt = runtime.lock().unwrap();
    !rt.cancel && rt.generation == generation
}

struct ProcessedPage {
    results: Vec<RefResult>,
    total: u64,
    raw_count: usize,
    themed_count: usize,
    provider: String,
    note: Option<String>,
    next: Option<search::SearchCursor>,
    rejected: usize,
    reject_reasons: String,
}

struct PageQuery<'a> {
    colors: &'a [Rgb],
    mode: search::ColorMode,
    theme_index: usize,
    prefs: search::Preferences,
    tags: &'a [String],
    min_score: u8,
}

fn process_search_page(
    outcome: search::FetchOutcome,
    query: PageQuery<'_>,
    runtime: &Arc<Mutex<SearchRuntimeState>>,
    generation: u64,
) -> ProcessedPage {
    let PageQuery {
        colors,
        mode,
        theme_index,
        prefs,
        tags,
        min_score,
    } = query;
    let search::FetchOutcome {
        mut hits,
        total,
        provider,
        note,
        next,
    } = outcome;
    let raw_count = hits.len();
    hits.retain(|hit| search::hit_matches_tags(hit, tags));
    search::prepare_themed_hits(&mut hits, theme_index);
    search::dedupe_hits(&mut hits);
    let themed_count = hits.len();
    let gallery_theme = search::uses_furbooru(theme_index);
    hits.sort_by_key(|h| std::cmp::Reverse(h.theme_score));
    let jobs = &hits[..hits.len().min(MAX_SEARCH_RESULTS)];
    let total_jobs = jobs.len();
    if total_jobs == 0 {
        return ProcessedPage {
            results: Vec::new(),
            total,
            raw_count,
            themed_count,
            provider,
            note,
            next,
            rejected: 0,
            reject_reasons: String::new(),
        };
    }
    {
        let mut rt = runtime.lock().unwrap();
        if !rt.cancel && rt.generation == generation {
            rt.done = 0;
            rt.total = total_jobs;
            rt.stage = format!("Загрузка и проверка превью: 0/{total_jobs}");
        }
    }
    let results: Mutex<Vec<Option<RefResult>>> =
        Mutex::new((0..total_jobs).map(|_| None).collect());
    let next_idx = AtomicUsize::new(0);
    let rejected_map: Mutex<std::collections::HashMap<&'static str, usize>> =
        Mutex::new(std::collections::HashMap::new());
    let workers = total_jobs.min(8);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let results = &results;
            let next_idx = &next_idx;
            let jobs = &jobs;
            let rejected_map = &rejected_map;
            let runtime = &runtime;
            scope.spawn(move || loop {
                if !runtime_is_current(runtime, generation) {
                    break;
                }
                let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                if idx >= jobs.len() {
                    break;
                }
                let mut hit = jobs[idx].clone();
                let res = (|| -> Option<RefResult> {
                    let img = match search::download_thumbnail(&hit.thumbnail_url) {
                        Ok(img) => img,
                        Err(_) => {
                            *rejected_map
                                .lock()
                                .unwrap()
                                .entry("не загрузилось превью (сеть/таймаут)")
                                .or_insert(0) += 1;
                            return None;
                        }
                    };
                    let rgba = img.into_rgba8();
                    let (q, palette) =
                        match search::analyze_with_preferences(&rgba, colors, mode, prefs) {
                            Ok(result) => result,
                            Err(reason) => {
                                *rejected_map.lock().unwrap().entry(reason).or_insert(0) += 1;
                                return None;
                            }
                        };
                    if let Some(reason) = search::image_reject_reason_with_threshold(
                        &q,
                        colors,
                        gallery_theme && search::is_furry_gallery_hit(&hit),
                        min_score,
                    ) {
                        *rejected_map.lock().unwrap().entry(reason).or_insert(0) += 1;
                        return None;
                    }
                    hit.score = q.match_score;
                    if hit.score < min_score {
                        *rejected_map
                            .lock()
                            .unwrap()
                            .entry("ниже порога схожести палитры")
                            .or_insert(0) += 1;
                        return None;
                    }
                    hit.palette = palette;
                    let thumb = if rgba.width() > 360 || rgba.height() > 240 {
                        image::DynamicImage::ImageRgba8(rgba)
                            .thumbnail(360, 240)
                            .into_rgba8()
                    } else {
                        rgba
                    };
                    Some(RefResult {
                        hit,
                        thumb,
                        object_unknown: false,
                        bytes: None,
                    })
                })();
                if !runtime_is_current(runtime, generation) {
                    break;
                }
                if let Some(r) = res {
                    results.lock().unwrap()[idx] = Some(r);
                }
                let mut rt = runtime.lock().unwrap();
                if !rt.cancel && rt.generation == generation {
                    rt.done = (rt.done + 1).min(total_jobs);
                    rt.stage = format!("Загрузка и проверка превью: {}/{}", rt.done, total_jobs);
                }
            });
        }
    });
    if !runtime_is_current(runtime, generation) {
        return ProcessedPage {
            results: Vec::new(),
            total,
            raw_count,
            themed_count,
            provider,
            note,
            next: None,
            rejected: 0,
            reject_reasons: "поиск отменён".to_string(),
        };
    }
    let mut out: Vec<RefResult> = results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect();
    for r in out.iter_mut() {
        r.hit.rank_score = if gallery_theme && search::is_furry_gallery_hit(&r.hit) {
            r.hit.score
        } else {
            prefs.rank(r.hit.score, r.hit.theme_score, theme_index)
        };
    }
    out.sort_by_key(|r| std::cmp::Reverse(r.hit.rank_score));
    diversify_authors(&mut out);
    let map = rejected_map.into_inner().unwrap();
    let rejected: usize = map.values().sum();
    let mut pairs: Vec<(&'static str, usize)> = map.into_iter().collect();
    pairs.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
    let reject_reasons = pairs
        .iter()
        .take(2)
        .map(|(r, c)| format!("{r} — {c}"))
        .collect::<Vec<_>>()
        .join("; ");
    ProcessedPage {
        results: out,
        total,
        raw_count,
        themed_count,
        provider,
        note,
        next,
        rejected,
        reject_reasons,
    }
}

fn diversify_authors(results: &mut Vec<RefResult>) {
    let mut counts = std::collections::HashMap::new();
    results.retain(|r| {
        if r.hit.author == "Неизвестный автор" || r.hit.source == "Pinterest" {
            return true;
        }
        let count = counts
            .entry(r.hit.author.trim().to_lowercase())
            .or_insert(0);
        *count += 1;
        *count <= 2
    });
}

fn reset_search_runtime(runtime: &Arc<Mutex<SearchRuntimeState>>) -> u64 {
    let mut rt = runtime.lock().unwrap();
    rt.cancel = false;
    rt.generation = rt.generation.wrapping_add(1);
    rt.stage = "Поиск референсов…".to_string();
    rt.done = 0;
    rt.total = 0;
    rt.started = Some(Instant::now());
    rt.generation
}

fn cancel_search_runtime(runtime: &Arc<Mutex<SearchRuntimeState>>) {
    let mut rt = runtime.lock().unwrap();
    rt.cancel = true;
    rt.generation = rt.generation.wrapping_add(1);
    rt.stage = "Отменено".to_string();
    rt.started = None;
}

fn clear_search(
    ui: &AppWindow,
    runtime: &Arc<Mutex<SearchRuntimeState>>,
    session: &Mutex<Option<SearchSession>>,
    store: &Mutex<Vec<RefResult>>,
) {
    cancel_search_runtime(runtime);
    *session.lock().unwrap() = None;
    ui.set_search_loading(false);
    ui.set_search_loading_more(false);
    ui.set_search_has_more(false);
    ui.set_search_progress("".into());
    ui.set_search_message("".into());
    ui.set_search_selected(-1);
    ui.set_ref_photo(Image::default());
    ui.set_ref_palette(ModelRc::default());
    ui.set_ref_link("".into());
    ui.set_search_results(model(std::iter::empty::<RefCard>()));
    ui.set_search_row_count(0);
    if let Ok(mut g) = store.lock() {
        g.clear();
    }
}

fn manual_ref_result(
    img: &image::RgbaImage,
    bytes: Vec<u8>,
    link: Option<String>,
    target: &[Rgb],
    mode: search::ColorMode,
    prefs: search::Preferences,
) -> anyhow::Result<RefResult> {
    let (score, palette, object_unknown) =
        match search::analyze_with_preferences(img, target, mode, prefs) {
            Ok((quality, palette)) => (quality.match_score, palette, false),
            Err(search::NO_OBJECT) => {
                let (_, palette) =
                    search::analyze_with_preferences(img, target, search::ColorMode::Scene, prefs)
                        .map_err(anyhow::Error::msg)?;
                (0, palette, true)
            }
            Err(reason) => anyhow::bail!(reason),
        };
    let link = link
        .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
        .unwrap_or_default();
    let source = if link.to_ascii_lowercase().contains("pinterest.") {
        "Pinterest (вставлено из буфера)"
    } else if link.is_empty() {
        "Буфер обмена"
    } else {
        "Буфер обмена / браузер"
    };
    let hit = search::SearchHit {
        id: "clipboard".to_string(),
        title: "Референс из буфера обмена".to_string(),
        author: "Скопировано вручную".to_string(),
        license: "Условия источника не определены".to_string(),
        license_url: String::new(),
        source: source.to_string(),
        landing_url: link,
        image_url: String::new(),
        thumbnail_url: String::new(),
        attribution: "Референс вставлен пользователем из буфера обмена".to_string(),
        score,
        palette,
        tags: vec!["ручной референс".to_string()],
        theme: "Вручную".to_string(),
        theme_score: 0,
        rank_score: score,
    };
    let thumb = if img.width() > 360 || img.height() > 240 {
        image::DynamicImage::ImageRgba8(img.clone())
            .thumbnail(360, 240)
            .to_rgba8()
    } else {
        img.clone()
    };
    Ok(RefResult {
        hit,
        thumb,
        object_unknown,
        bytes: Some(bytes),
    })
}

fn displayed_score(r: &RefResult) -> i32 {
    if r.object_unknown {
        -1
    } else {
        i32::from(r.hit.score)
    }
}

fn ref_card(idx: usize, r: &RefResult) -> RefCard {
    RefCard {
        idx: idx as i32,
        title: r.hit.title.clone().into(),
        author: r.hit.author.clone().into(),
        score: displayed_score(r),
        theme: r.hit.theme.clone().into(),
        theme_score: if search::is_furry_gallery_hit(&r.hit) {
            0
        } else {
            r.hit.theme_score as i32
        },
        thumb: rgba_to_slint(&r.thumb),
        palette: model(r.hit.palette.iter().map(|&c| swatch(c))),
    }
}

fn ref_reason(r: &RefResult) -> String {
    if r.object_unknown {
        return "Не удалось отделить объект от фона. Совпадение не оценивалось.".into();
    }
    if search::is_furry_gallery_hit(&r.hit) {
        return format!(
            "{} · иллюстрации по теме «{}», подбор по палитре",
            r.hit.source, r.hit.theme
        );
    }
    if r.hit.theme_score > 0 {
        let tags = if r.hit.tags.is_empty() {
            "теги не указаны".to_string()
        } else {
            r.hit
                .tags
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        };
        format!(
            "Тема «{}»: {}% · теги: {}",
            r.hit.theme, r.hit.theme_score, tags
        )
    } else if r.hit.theme == "Все" {
        if r.hit.tags.is_empty() {
            "Без темы: подбор по палитре".to_string()
        } else {
            format!(
                "Без темы: подбор по палитре · теги: {}",
                r.hit
                    .tags
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    } else {
        "Ручной референс из буфера: совпадение с рабочей палитрой".to_string()
    }
}

fn set_ref_selected(ui: &AppWindow, r: &RefResult, idx: usize) {
    ui.set_search_selected(idx as i32);
    ui.set_ref_photo(rgba_to_slint(&r.thumb));
    ui.set_ref_title(r.hit.title.clone().into());
    ui.set_ref_author(r.hit.author.clone().into());
    ui.set_ref_license(r.hit.license.clone().into());
    ui.set_ref_source(r.hit.source.clone().into());
    ui.set_ref_link(r.hit.landing_url.clone().into());
    ui.set_ref_score(displayed_score(r));
    ui.set_ref_theme(r.hit.theme.clone().into());
    ui.set_ref_reason(ref_reason(r).into());
    ui.set_ref_palette(model(r.hit.palette.iter().map(|&c| swatch(c))));
}

#[cfg(windows)]
fn copy_rgba_to_clipboard(ui: &AppWindow, img: &image::RgbaImage) -> anyhow::Result<()> {
    use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    // Готовим оба формата до открытия буфера. Windows нужен HWND владельца после EmptyClipboard.
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)?;
    let mut bmp = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bmp, image::ImageFormat::Bmp)?;
    let dib = bmp
        .get_ref()
        .get(14..)
        .context("Не удалось подготовить DIB")?;
    let format = clipboard_win::register_format("PNG").context("Недоступен формат PNG")?;
    ui.window()
        .with_winit_window(|window| -> anyhow::Result<()> {
            let RawWindowHandle::Win32(owner) = window.window_handle()?.as_raw() else {
                anyhow::bail!("Нет окна Windows")
            };
            let _board = clipboard_win::Clipboard::new_attempts_for(owner.hwnd.get() as _, 10)
                .map_err(|e| anyhow::anyhow!("Буфер обмена занят ({e})"))?;
            clipboard_win::empty()
                .map_err(|e| anyhow::anyhow!("Не удалось очистить буфер ({e})"))?;
            clipboard_win::raw::set_without_clear(format.get(), png.get_ref())
                .map_err(|e| anyhow::anyhow!("Ошибка записи PNG ({e})"))?;
            clipboard_win::raw::set_without_clear(clipboard_win::formats::CF_DIB, dib)
                .map_err(|e| anyhow::anyhow!("Записан только PNG, ошибка DIB ({e})"))?;
            Ok(())
        })
        .context("Нет окна для копирования")?
}

#[cfg(not(windows))]
fn copy_rgba_to_clipboard(_ui: &AppWindow, img: &image::RgbaImage) -> anyhow::Result<()> {
    let mut board = arboard::Clipboard::new().context("буфер обмена недоступен")?;
    let (w, h) = img.dimensions();
    board
        .set_image(arboard::ImageData {
            width: w as usize,
            height: h as usize,
            bytes: std::borrow::Cow::Borrowed(img.as_raw()),
        })
        .context("Не удалось записать картинку в буфер обмена")?;
    Ok(())
}

fn open_external_url(url: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        url.starts_with("https://") || url.starts_with("http://"),
        "Недопустимая ссылка"
    );
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .arg(url)
            .spawn()
            .context("Не удалось открыть браузер")?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .context("Не удалось открыть браузер")?;
    }
    Ok(())
}

fn safe_file_stem(title: &str) -> String {
    let clean: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let clean = clean.trim_matches('_');
    if clean.is_empty() {
        "reference".into()
    } else {
        clean.to_string()
    }
}

fn export_file_name(title: &str) -> String {
    let clean: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect();
    let clean = clean.trim_matches('_');
    if clean.is_empty() {
        "palette.json".into()
    } else {
        format!("{clean}.json")
    }
}

fn export_colors(title: &str, colors: &ModelRc<Swatch>) -> anyhow::Result<bool> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Палитра JSON", &["json"])
        .set_file_name(export_file_name(title))
        .save_file()
    else {
        return Ok(false);
    };
    let name = if title.trim().is_empty() {
        "Палитра"
    } else {
        title.trim()
    };
    write_export_titled(&path, name, colors)?;
    Ok(true)
}

fn write_export_titled(
    path: &std::path::Path,
    title: &str,
    colors: &ModelRc<Swatch>,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
        "Выберите файл с расширением .json"
    );
    anyhow::ensure!(colors.row_count() > 0, "Нет цветов для экспорта");
    for library in [palette::palettes_path(), collections::path()] {
        anyhow::ensure!(
            path.to_string_lossy().to_lowercase() != library.to_string_lossy().to_lowercase(),
            "Нельзя перезаписать файл избранного или подборок. Выберите другое имя файла."
        );
        // С21: сравниваем канонические пути (защита от ссылок/альтернативных написаний)
        // и пишем атомарно, не обрезая существующий файл до завершения записи.
        let canonical_or_parent = |p: &std::path::Path| -> Option<PathBuf> {
            if p.exists() {
                std::fs::canonicalize(p).ok()
            } else {
                let parent = p.parent()?.canonicalize().ok()?;
                let name = p.file_name()?;
                Some(parent.join(name))
            }
        };
        if let (Some(target), Some(lib)) =
            (canonical_or_parent(path), canonical_or_parent(&library))
        {
            anyhow::ensure!(
                target != lib,
                "Нельзя перезаписать файл избранного или подборок. Выберите другое имя файла."
            );
        }
    }
    let palette = PaletteData::from_rgb(title, &colors.iter().map(|s| rgb(&s)).collect::<Vec<_>>());
    let json = serde_json::to_vec_pretty(&palette)?;
    palette::atomic_write(path, &json)?;
    Ok(())
}

/// Добавляет палитру в избранное; одинаковый набор цветов дважды не сохраняется.
fn add_favorite(
    items: &mut Vec<PaletteData>,
    title: &str,
    colors: &[Rgb],
) -> anyhow::Result<String> {
    anyhow::ensure!(!colors.is_empty(), "Добавьте цвета перед сохранением");
    if let Some(existing) = items.iter().find(|p| p.rgb() == colors) {
        return Ok(format!("«{}» уже в избранном", existing.name));
    }
    let name = unique_name(title, items);
    items.insert(0, PaletteData::from_rgb(&name, colors));
    Ok(format!("«{name}» добавлено в избранное"))
}

fn start_check(
    weak: slint::Weak<AppWindow>,
    pending: Arc<Mutex<Option<update::ReleaseInfo>>>,
    quiet: bool,
) {
    if let Some(ui) = weak.upgrade() {
        if ui.get_update_busy() {
            return;
        }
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
                        ui.set_status(
                            format!(
                                "Вышла версия {}. Скачайте обновление для проверки.",
                                info.version
                            )
                            .into(),
                        );
                    }
                    if let Ok(mut slot) = pending.lock() {
                        *slot = Some(info);
                    }
                }
                Ok(None) => {
                    if !quiet {
                        ui.set_update_available(false);
                        ui.set_update_text("Версия актуальна".into());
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

fn setup_editor(ui: &AppWindow) {
    ui.set_wheel(wheel_image());
    ui.set_app_version(VERSION.into());
    let presets = rows(&palette::presets());
    if let Some(first) = presets.row_data(0) {
        if let Some(c) = first.colors.row_data(0) {
            select(ui, rgb(&c));
        }
        ui.set_palette(first.colors.clone());
        ui.set_preview(first);
    }
    ui.set_presets(presets);
    ui.set_moods(model(
        generator::MOODS
            .iter()
            .map(|s| slint::SharedString::from(*s)),
    ));

    let w = ui.as_weak();
    ui.on_generate(move |mood| {
        let Some(ui) = w.upgrade() else { return };
        let Some(title) = generator::MOODS.get(mood as usize) else {
            return;
        };
        let number = ui.get_variant().saturating_add(1);
        ui.set_variant(number);
        let locked: Vec<_> = ui
            .get_preview()
            .colors
            .iter()
            .map(|c| c.locked.then(|| rgb(&c)))
            .collect();
        let colors = generator::generate(mood as usize, number as u64, &locked);
        let preview = row(&format!("{title} №{number}"), colors);
        for (i, c) in preview.colors.iter().enumerate() {
            if locked.get(i).is_some_and(Option::is_some) {
                preview.colors.set_row_data(i, Swatch { locked: true, ..c });
            }
        }
        ui.set_preview(preview);
        set_status(
            &ui,
            "Вариант готов. Закрепите до двух цветов для следующего варианта.",
        );
    });

    let w = ui.as_weak();
    ui.on_toggle_lock(move |i| {
        let Some(ui) = w.upgrade() else { return };
        let colors = ui.get_preview().colors;
        let Some(c) = colors.row_data(i as usize) else {
            return;
        };
        if !c.locked && colors.iter().filter(|s| s.locked).count() >= 2 {
            set_status(
                &ui,
                "Можно закрепить два цвета. Сначала открепите один из них.",
            );
            return;
        }
        // Превью не должно менять общую модель пресета или сохранённого набора.
        let mut preview = ui.get_preview();
        preview.colors = model(colors.iter().enumerate().map(|(index, mut s)| {
            if index == i as usize {
                s.locked = !s.locked;
            }
            s
        }));
        ui.set_preview(preview);
        set_status(
            &ui,
            if c.locked {
                "Цвет откреплён"
            } else {
                "Цвет закреплён для генерации"
            },
        );
    });

    let w = ui.as_weak();
    ui.on_set_hsv(move |h, s, v| {
        if let Some(ui) = w.upgrade() {
            set_hsv(&ui, h, s, v);
        }
    });
    let w = ui.as_weak();
    ui.on_select_scheme(move |index| {
        let Some(ui) = w.upgrade() else { return };
        let index = index.clamp(0, HARMONIES.len() as i32 - 1);
        ui.set_scheme(index);
        update_scheme(&ui);
        let count = ui.get_scheme_colors().row_count();
        set_status(
            &ui,
            format!(
                "{}: {} цветов. «Заменить палитру» или «Добавить цвета».",
                HARMONIES[index as usize].0, count
            ),
        );
    });
    let w = ui.as_weak();
    ui.on_select_scheme_color(move |i| {
        let Some(ui) = w.upgrade() else { return };
        if let Some(c) = ui.get_scheme_colors().row_data(i as usize) {
            select(&ui, rgb(&c));
        }
    });
    let w = ui.as_weak();
    ui.on_pick_wheel(move |dx, dy, radius, press| {
        let Some(ui) = w.upgrade() else { return };
        if press {
            let scheme = ui.get_scheme_colors();
            // Маркеры комплекта: клик по любому, кроме базового, делает его новым базовым.
            if scheme.row_count() > 0 {
                let dist = |c: &Swatch| {
                    let (sin, cos) = c.hue.to_radians().sin_cos();
                    (dx - cos * c.sat * radius).hypot(dy - sin * c.sat * radius)
                };
                let base_d = scheme
                    .row_data(0)
                    .map(|c| dist(&c))
                    .unwrap_or(f32::INFINITY);
                if base_d > 14. {
                    let other = scheme
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(i, c)| (i, dist(&c)))
                        .min_by(|a, b| a.1.total_cmp(&b.1));
                    if let Some((i, d)) = other {
                        if d <= 13. {
                            if let Some(c) = scheme.row_data(i) {
                                select(&ui, rgb(&c));
                                set_status(&ui, format!("Базовый цвет комплекта — {}", c.hex));
                                return;
                            }
                        }
                    }
                }
            }
            let nearest = ui
                .get_palette()
                .iter()
                .map(|c| {
                    let (sin, cos) = c.hue.to_radians().sin_cos();
                    let d = (dx - cos * c.sat * radius).hypot(dy - sin * c.sat * radius);
                    (c, d)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((c, d)) = nearest {
                if d <= 10. {
                    select(&ui, rgb(&c));
                    return;
                }
            }
        }
        let h = dy.atan2(dx).to_degrees().rem_euclid(360.);
        let sat = (dx.hypot(dy) / radius.max(1.)).min(1.);
        set_hsv(&ui, h, sat, ui.get_val());
    });

    let w = ui.as_weak();
    ui.on_edit_color(move |kind, text| {
        let Some(ui) = w.upgrade() else { return };
        let (color, error) = match kind.as_str() {
            "RGB" => (
                Rgb::parse_rgb(&text),
                "RGB — три целых числа от 0 до 255 через запятую",
            ),
            "HSL" => (
                Rgb::parse_hsl(&text),
                "HSL — тон 0–360°, насыщенность и светлота 0–100 %",
            ),
            _ => (Rgb::from_hex(&text), "Введите HEX в виде #RRGGBB или #RGB"),
        };
        match color {
            Some(c) => select(&ui, c),
            None => set_status(&ui, error),
        }
    });
    let w = ui.as_weak();
    ui.on_copy_text(move |text| {
        let Some(ui) = w.upgrade() else { return };
        if text.is_empty() {
            set_status(&ui, "Нет цветов для копирования");
            return;
        }
        next_copy_generation();
        match copy_text(&text) {
            Ok(()) => set_status(
                &ui,
                if text.chars().count() > 120 {
                    "Скопировано в буфер обмена (длинный URL скрыт в статусе)".to_string()
                } else {
                    format!("Скопировано: {text}")
                },
            ),
            Err(e) => set_status(&ui, format!("Ошибка буфера обмена: {e}")),
        }
    });
    let w = ui.as_weak();
    ui.on_copy_list(move |colors| {
        if let Some(ui) = w.upgrade() {
            let hex = colors
                .iter()
                .map(|s| s.hex.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            ui.invoke_copy_text(hex.into());
        }
    });
    let w = ui.as_weak();
    ui.on_apply_list(move |colors| {
        let Some(ui) = w.upgrade() else { return };
        let mut unique = Vec::new();
        for c in colors.iter().map(|s| rgb(&s)) {
            if !unique.contains(&c) {
                unique.push(c);
            }
        }
        if unique.len() > MAX_COLORS {
            set_status(&ui, "Больше 8 цветов. Палитра не изменилась.");
            return;
        }
        if let Some(&first) = unique.first() {
            select(&ui, first);
        }
        if ui.get_page() == 0 && !unique.is_empty() {
            ui.set_page(1);
        }
        set_working(&ui, unique, false);
        set_status(
            &ui,
            if ui.get_palette().row_count() == 0 {
                "Палитра очищена"
            } else {
                "Рабочая палитра заменена"
            },
        );
    });
    let w = ui.as_weak();
    ui.on_undo_palette(move || {
        let Some(ui) = w.upgrade() else { return };
        if !ui.get_can_undo() {
            return;
        }
        let colors: Vec<_> = ui.get_previous_palette().iter().map(|s| rgb(&s)).collect();
        if let Some(&first) = colors.first() {
            select(&ui, first);
        }
        set_working(&ui, colors, true);
        set_status(&ui, "Палитра восстановлена");
    });
    let w = ui.as_weak();
    ui.on_add_list(move |colors| {
        let Some(ui) = w.upgrade() else { return };
        let mut current: Vec<_> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
        let additions: Vec<_> = colors.iter().map(|s| rgb(&s)).collect();
        match append_colors(&mut current, &additions) {
            Ok(()) => {
                let n = current.len();
                set_working(&ui, current, false);
                set_status(&ui, format!("Цвета добавлены · {n} из 8"));
            }
            Err(e) => set_status(&ui, e),
        }
    });
    let w = ui.as_weak();
    ui.on_add_hex(move |hex| {
        if let (Some(ui), Some(c)) = (w.upgrade(), Rgb::from_hex(&hex)) {
            ui.invoke_add_list(model(std::iter::once(swatch(c))));
        }
    });
    let w = ui.as_weak();
    ui.on_remove_color(move |index| {
        let Some(ui) = w.upgrade() else { return };
        let mut colors: Vec<_> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
        if (index as usize) < colors.len() {
            colors.remove(index as usize);
            set_working(&ui, colors, false);
            set_status(&ui, "Цвет удалён из палитры");
        }
    });
}

fn log_migration_error(text: &str) {
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        let dir = PathBuf::from(dir).join("ArronaxColour");
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("migration.log"), text);
    }
}

#[cfg(windows)]
fn wide_str(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn start_menu_rusty_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Rusty Inc")
}

/// Создаёт .lnk через COM (IShellLinkW + IPersistFile) без внешних скриптов.
#[cfg(windows)]
fn create_shortcut(
    lnk_path: &std::path::Path,
    target: &std::path::Path,
    args: &str,
    workdir: &std::path::Path,
    description: &str,
) -> anyhow::Result<()> {
    use windows::core::{Interface, BSTR, GUID, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::IShellLinkW;
    if let Some(parent) = lnk_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let clsid = GUID {
        data1: 0x0002_1401,
        data2: 0,
        data3: 0,
        data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46],
    };
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER)
            .context("Не удалось создать ярлык (IShellLinkW)")?;
        let target_s = target.to_string_lossy();
        let dir_s = workdir.to_string_lossy();
        link.SetPath(&BSTR::from(target_s.as_ref()))?;
        link.SetWorkingDirectory(&BSTR::from(dir_s.as_ref()))?;
        if !args.is_empty() {
            link.SetArguments(&BSTR::from(args))?;
        }
        link.SetIconLocation(&BSTR::from(target_s.as_ref()), 0)?;
        link.SetDescription(&BSTR::from(description))?;
        let persist: IPersistFile = link.cast()?;
        let w = wide_str(&lnk_path.to_string_lossy());
        persist.Save(PCWSTR(w.as_ptr()), true)?;
    }
    Ok(())
}

#[cfg(windows)]
fn write_install_registry(dir: &std::path::Path, target: &std::path::Path) -> anyhow::Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_WRITE,
        REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    let sub = wide_str(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{7E4B8D3A-6C21-4F6B-9E2A-3A5C1D9B7F50}_is1",
    );
    let mut key = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    anyhow::ensure!(err.0 == 0, "Не удалось открыть раздел реестра установки");
    let result = (|| -> anyhow::Result<()> {
        let set_sz = |name: &str, value: &str| -> anyhow::Result<()> {
            let n = wide_str(name);
            let v = wide_str(value);
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    v.as_ptr() as *const u8,
                    v.len() * std::mem::size_of::<u16>(),
                )
            };
            let e = unsafe { RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)) };
            anyhow::ensure!(e.0 == 0, "Ошибка записи параметра реестра {name}");
            Ok(())
        };
        let set_dw = |name: &str, value: u32| -> anyhow::Result<()> {
            let n = wide_str(name);
            let bytes = value.to_le_bytes();
            let e =
                unsafe { RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_DWORD, Some(&bytes)) };
            anyhow::ensure!(e.0 == 0, "Ошибка записи параметра реестра {name}");
            Ok(())
        };
        set_sz("DisplayName", "Arronax Colour")?;
        set_sz("DisplayVersion", VERSION)?;
        set_sz("Publisher", "Rusty Inc")?;
        set_sz("InstallLocation", &dir.to_string_lossy())?;
        set_sz("DisplayIcon", &format!("{},0", target.to_string_lossy()))?;
        set_sz(
            "UninstallString",
            &format!("\"{}\" --uninstall", target.to_string_lossy()),
        )?;
        set_dw("NoModify", 1)?;
        set_dw("NoRepair", 1)?;
        Ok(())
    })();
    unsafe {
        let _ = RegCloseKey(key);
    }
    result
}

#[cfg(windows)]
fn delete_install_registry() {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    let sub = wide_str(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{7E4B8D3A-6C21-4F6B-9E2A-3A5C1D9B7F50}_is1",
    );
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));
    }
}

#[cfg(windows)]
fn notify_shell_dir(dir: &std::path::Path) {
    use windows::Win32::UI::Shell::{
        SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNE_UPDATEDIR, SHCNF_IDLIST, SHCNF_PATHW,
    };
    let w = wide_str(&dir.to_string_lossy());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_PATHW,
            Some(w.as_ptr() as *const std::ffi::c_void),
            None,
        );
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
    }
}

/// Копирует переносимую/обновлённую копию в папку пользователя, создаёт ярлыки «Пуск» → Rusty Inc
/// и запись в «Программы и компоненты» нативными Win32 API (без PowerShell и скриптов).
#[cfg(windows)]
fn migrate_to_install(current: &std::path::Path) -> anyhow::Result<()> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    let dir = update::install_dir();
    let target = update::installed_exe();
    anyhow::ensure!(
        update::migration_allowed(env!("CARGO_PKG_VERSION"), current, &dir),
        "В папке установки уже есть более новая или неподтверждённая версия — автоматическая миграция отменена"
    );
    std::fs::create_dir_all(&dir).context("Не удалось создать папку установки")?;
    let tmp = dir.join("arronax-colour.exe.new");
    let mut created_target = false;
    if !update::same_path(current, &target) {
        std::fs::copy(current, &tmp)
            .context("Не удалось скопировать программу в папку установки")?;
        if target.exists() {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("Файл установки уже существует — миграция отменена");
        }
        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).context("Не удалось заменить программу в папке установки");
        }
        created_target = true;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let folder = start_menu_rusty_dir();
    let result = (|| -> anyhow::Result<()> {
        create_shortcut(
            &folder.join("Arronax Colour.lnk"),
            &target,
            "",
            &dir,
            "Arronax Colour",
        )?;
        // Если установщик Inno уже есть, его штатный деинсталлятор остаётся владельцем записи.
        if !dir.join("unins000.exe").exists() {
            create_shortcut(
                &folder.join("Удалить Arronax Colour.lnk"),
                &target,
                "--uninstall",
                &dir,
                "Удалить Arronax Colour",
            )?;
            write_install_registry(&dir, &target)?;
        }
        update::write_owned_marker(&dir, env!("CARGO_PKG_VERSION"))?;
        notify_shell_dir(&folder);
        Ok(())
    })();
    unsafe {
        CoUninitialize();
    }
    if let Err(e) = result {
        if created_target {
            let _ = std::fs::remove_file(&target);
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Удаление устаревшей переносимой установки: удаляются только известные файлы
/// приложения, без рекурсивного удаления каталога и чужих файлов.
/// Пользовательские палитры в %APPDATA%\ArronaxColour сохраняются.
#[cfg(windows)]
fn run_uninstall() -> anyhow::Result<()> {
    let dir = update::install_dir();
    let folder = start_menu_rusty_dir();

    // Запущенный EXE нельзя удалить напрямую: сначала проверяем право на очистку,
    // затем уносим его во временную папку и удаляем только известные файлы.
    anyhow::ensure!(
        dir.is_absolute(),
        "Не удалось определить папку установки — удаление отменено"
    );
    let cur = std::env::current_exe().ok();
    let mut moved = None;
    if let Some(cur) = cur.as_deref() {
        if update::same_path(cur.parent().unwrap_or(std::path::Path::new("")), &dir) {
            let tmp =
                std::env::temp_dir().join(format!("arronax-colour-old-{}.exe", std::process::id()));
            std::fs::rename(cur, &tmp)
                .context("Не удалось подготовить запущенный EXE к удалению")?;
            moved = Some(tmp);
        }
    }
    let leftovers = update::safe_cleanup_install_dir(&dir)?;
    let _ = std::fs::remove_file(folder.join("Arronax Colour.lnk"));
    let _ = std::fs::remove_file(folder.join("Удалить Arronax Colour.lnk"));
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let _ = std::fs::remove_file(
            PathBuf::from(profile)
                .join("Desktop")
                .join("Arronax Colour.lnk"),
        );
    }
    delete_install_registry();
    let _ = leftovers;
    if let Some(tmp) = moved {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
        let w = wide_str(&tmp.to_string_lossy());
        // Пытаемся попросить Windows удалить временный файл при перезагрузке (может требовать прав).
        unsafe {
            let _ = MoveFileExW(
                PCWSTR(w.as_ptr()),
                PCWSTR::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
    }
    notify_shell_dir(&folder);
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    {
        if args.iter().any(|a| a == "--uninstall") {
            let _ = run_uninstall();
            return Ok(());
        }
        // Старые переносимые копии (0.1.0–0.6.x), обновлённые автозаменой EXE, при первом запуске
        // новой версии переезжают в папку пользователя с ярлыком в «Пуск» → Rusty Inc.
        if !cfg!(debug_assertions)
            && !args.iter().any(|a| a == "--portable")
            && std::env::var_os("ARRONAX_NO_MIGRATE").is_none()
        {
            if let Ok(current) = std::env::current_exe() {
                let target = update::installed_exe();
                if update::same_path(&current, &target) {
                    // Штатная копия: обновляем owned-метку с актуальной версией.
                    let _ = update::write_owned_marker(
                        target.parent().unwrap_or(std::path::Path::new(".")),
                        env!("CARGO_PKG_VERSION"),
                    );
                } else if update::migration_allowed(
                    env!("CARGO_PKG_VERSION"),
                    &current,
                    target.parent().unwrap_or(std::path::Path::new("")),
                ) {
                    match migrate_to_install(&current) {
                        Ok(()) => {
                            if std::process::Command::new(&target).spawn().is_ok() {
                                return Ok(());
                            }
                            log_migration_error("Не удалось запустить установленную копию");
                        }
                        Err(e) => log_migration_error(&format!("{e:#}")),
                    }
                }
            }
        }
    }
    let _ = args;
    let ui = AppWindow::new()?;
    let pending = Arc::new(Mutex::new(None));
    setup_editor(&ui);
    setup_sphere(&ui);
    setup_anatomy(&ui);
    setup_skull(&ui);
    ui.set_saved_tags(model(load_saved_tags().into_iter().map(Into::into)));
    {
        let w = ui.as_weak();
        ui.on_toggle_search_tag(move |tag| {
            let Some(ui) = w.upgrade() else { return };
            let mut tags = search::parse_tags(&ui.get_search_tags());
            let wanted: Vec<String> = search::parse_tags(&tag);
            if wanted.iter().all(|t| tags.contains(t)) {
                tags.retain(|t| !wanted.contains(t));
            } else {
                for t in wanted {
                    if !tags.contains(&t) {
                        tags.push(t);
                    }
                }
            }
            ui.set_search_tags(tags.join(", ").into());
            ui.invoke_invalidate_search();
        });
    }
    {
        let w = ui.as_weak();
        ui.on_remember_tags(move |text| {
            let Some(ui) = w.upgrade() else { return };
            remember_tags(&ui, &text);
            set_status(&ui, "Теги сохранены для быстрого выбора");
        });
    }
    match palette::load_saved(&palette::palettes_path()) {
        Ok(saved) => {
            ui.set_saved(rows(&saved));
            set_status(&ui, "Выберите набор или создайте свой вариант");
        }
        Err(e) => set_status(
            &ui,
            format!("Не удалось прочитать сохранённые палитры: {e}"),
        ),
    }

    let w = ui.as_weak();
    collections::setup(&ui);
    ui.on_save_list(move |title, colors| {
        let Some(ui) = w.upgrade() else { return };
        let colors: Vec<Rgb> = colors.iter().map(|s| rgb(&s)).collect();
        if colors.is_empty() {
            set_status(&ui, "Добавьте цвета перед сохранением");
            return;
        }
        edit_library(&ui, |items| add_favorite(items, &title, &colors));
    });
    let w = ui.as_weak();
    ui.on_delete_saved(move |idx| {
        let Some(ui) = w.upgrade() else { return };
        let Some(old) = ui.get_saved().row_data(idx as usize) else {
            return;
        };
        edit_library(&ui, |items| {
            let expected = PaletteData::from_rgb(
                &old.name,
                &old.colors.iter().map(|s| rgb(&s)).collect::<Vec<_>>(),
            );
            anyhow::ensure!(
                items.get(idx as usize) == Some(&expected),
                "Библиотека изменилась. Откройте приложение заново."
            );
            items.remove(idx as usize);
            Ok(format!("«{}» убрано из избранного", old.name))
        });
    });
    let w = ui.as_weak();
    ui.on_pick_image(move || {
        let Some(ui) = w.upgrade() else { return };
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Изображения", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .pick_file()
        {
            open_image(&ui, path);
        }
    });
    let w = ui.as_weak();
    ui.on_paste_image(move || {
        if let Some(ui) = w.upgrade() {
            paste_image(&ui);
        }
    });
    let w = ui.as_weak();
    let mut ctrl_down = false;
    ui.window().on_winit_window_event(move |_, event| {
        if let Some(ui) = w.upgrade() {
            match event {
                WindowEvent::ModifiersChanged(modifiers) => {
                    ctrl_down = modifiers.state().control_key();
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    if event.state == ElementState::Pressed && !event.repeat {
                        if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
                            if ui.get_skull_viewer_open() {
                                ui.invoke_skull_close_viewer();
                            } else if ui.get_search_loading() || ui.get_search_loading_more() {
                                ui.invoke_cancel_search();
                            }
                        }
                        // В9: при фокусе в текстовом поле не перехватываем Ctrl+V —
                        // вставка текста/ссылки должна обрабатываться самим полем.
                        if ctrl_down
                            && !ui.get_text_input_focused()
                            && event.physical_key == PhysicalKey::Code(KeyCode::KeyV)
                        {
                            paste_image(&ui);
                        }
                    }
                }
                WindowEvent::DroppedFile(path) => {
                    ui.set_dragging(false);
                    open_image(&ui, path.clone());
                }
                WindowEvent::HoveredFile(_) => ui.set_dragging(true),
                WindowEvent::HoveredFileCancelled => ui.set_dragging(false),
                _ => {}
            }
        }
        EventResult::Propagate
    });
    let w = ui.as_weak();
    ui.on_export_image(move || {
        let Some(ui) = w.upgrade() else { return };
        if ui.get_extracted().row_count() == 0 {
            return;
        }
        match export_colors("Из изображения", &ui.get_extracted()) {
            Ok(true) => set_status(&ui, "Палитра экспортирована в JSON"),
            Ok(false) => {}
            Err(e) => set_status(
                &ui,
                format!("Не удалось создать файл. Выберите новое имя. {e}"),
            ),
        }
    });
    let w = ui.as_weak();
    ui.on_export_list(move |title, colors| {
        let Some(ui) = w.upgrade() else { return };
        if colors.row_count() == 0 {
            return;
        }
        match export_colors(title.as_str(), &colors) {
            Ok(true) => set_status(
                &ui,
                if title.trim().is_empty() {
                    "Палитра экспортирована в JSON".to_string()
                } else {
                    format!("Палитра «{title}» экспортирована в JSON")
                },
            ),
            Ok(false) => {}
            Err(e) => set_status(
                &ui,
                format!("Не удалось создать файл. Выберите новое имя. {e}"),
            ),
        }
    });
    {
        let w = ui.as_weak();
        let p = pending.clone();
        ui.on_check_update(move || start_check(w.clone(), p.clone(), false));
    }
    {
        let w = ui.as_weak();
        let p = pending.clone();
        let verified = Arc::new(Mutex::new(None));
        let ready = verified.clone();
        ui.on_install_update(move || {
            let info = p.lock().ok().and_then(|g| g.clone());
            let Some(info) = info else {
                return;
            };
            let Some(ui) = w.upgrade() else { return };
            if ui.get_update_busy() {
                return;
            }
            ui.set_update_busy(true);
            ui.set_update_text("Загрузка…".into());
            ui.set_status(format!("Скачиваем версию {} с GitHub…", info.version).into());
            let weak = w.clone();
            let ready = ready.clone();
            std::thread::spawn(move || {
                let res = update::VerifiedInstaller::download(&info);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    match res {
                        Ok(installer) => {
                            *ready.lock().unwrap() = Some(installer);
                            ui.set_update_ready_version(info.version.to_string().into());
                            ui.set_update_text("Готово к установке".into());
                            set_status(&ui, "Обновление скачано и проверено");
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
        let w = ui.as_weak();
        ui.on_confirm_update(move |install| {
            let Some(ui) = w.upgrade() else { return };
            let Some(installer) = verified.lock().unwrap().take() else {
                return;
            };
            ui.set_update_ready_version("".into());
            if !install {
                ui.set_update_busy(false);
                ui.set_update_text("Обновление отложено".into());
                set_status(&ui, "Установщик не запущен");
                return;
            }
            match installer.launch() {
                Ok(()) => {
                    ui.set_update_text("Перезапуск…".into());
                    let _ = slint::quit_event_loop();
                }
                Err(e) => {
                    ui.set_update_busy(false);
                    ui.set_update_text("Ошибка обновления".into());
                    set_status(&ui, format!("Не удалось обновить: {e}"));
                }
            }
        });
    }

    // Поиск референсов по палитре: Openverse (без ключа) и Pinterest API (OAuth-токен владельца).
    let ref_results: Arc<Mutex<Vec<RefResult>>> = Arc::new(Mutex::new(Vec::new()));
    let pinterest_token: Arc<Mutex<Option<String>>> =
        Arc::new(Mutex::new(search::load_pinterest_token()));
    let pinterest_token_version = Arc::new(AtomicU64::new(0));
    ui.set_pinterest_has_token(pinterest_token.lock().unwrap().is_some());
    let search_runtime: Arc<Mutex<SearchRuntimeState>> =
        Arc::new(Mutex::new(SearchRuntimeState::default()));
    let search_session: Arc<Mutex<Option<SearchSession>>> = Arc::new(Mutex::new(None));
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_invalidate_search(move || {
            let Some(ui) = w.upgrade() else { return };
            clear_search(&ui, &runtime, &session, &store);
            if ui.get_page() == 3 {
                set_status(&ui, "Параметры поиска изменились");
            }
        });
    }
    let _search_progress_timer = {
        let weak = ui.as_weak();
        let runtime = search_runtime.clone();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(200),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                if !ui.get_search_loading() && !ui.get_search_loading_more() {
                    return;
                }
                let rt = runtime.lock().unwrap();
                let elapsed = rt.started.map(|s| s.elapsed().as_secs()).unwrap_or(0);
                let stage = if rt.stage.is_empty() {
                    "Поиск референсов…".to_string()
                } else {
                    rt.stage.clone()
                };
                ui.set_search_progress(format!("{stage} · прошло {elapsed} с").into());
            },
        );
        timer
    };
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let token_state = pinterest_token.clone();
        let token_version_state = pinterest_token_version.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_search_images(move || {
            let Some(ui) = w.upgrade() else { return };
            if ui.get_search_loading() || ui.get_search_loading_more() {
                return;
            }
            let colors: Vec<Rgb> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
            if colors.is_empty() {
                ui.set_search_message(
                    "Рабочая палитра пуста — соберите цвета в «Кругах» или перенесите из «Изображения» кнопкой «Заменить палитру»."
                        .into(),
                );
                set_status(
                    &ui,
                    "Для поиска референсов сначала соберите рабочую палитру",
                );
                return;
            }
            let source = ui.get_search_source();
            let token = token_state.lock().unwrap().clone();
            if source == 1 && token.is_none() {
                ui.set_search_message(
                    "Нет токена Pinterest API. Вставьте OAuth-токен с правом pins:read в поле «Токен Pinterest» и нажмите «Сохранить токен», либо используйте «Pinterest в браузере» и «Вставить картинку из буфера»."
                        .into(),
                );
                set_status(
                    &ui,
                    "Для поиска в Pinterest нужен токен Pinterest API (pins:read)",
                );
                return;
            }
            let raw_keywords = ui.get_search_query().trim().to_string();
            let tags = search::parse_tags(&ui.get_search_tags());
            if !tags.is_empty() {
                remember_tags(&ui, &ui.get_search_tags());
            }
            let keywords = effective_keywords(&raw_keywords, &tags);
            let min_score = search_threshold(&ui);
            let mode = color_mode(&ui);
            let prefs = preferences(&ui);
            let token_for_search = if source == 1 { token } else { None };
            let token_version = token_version_state.load(Ordering::SeqCst);
            let theme_index = ui
                .get_search_theme()
                .clamp(0, search::theme_count().saturating_sub(1) as i32)
                as usize;
            let theme_label = search::theme_by_index(theme_index).label.to_string();
            let gallery_search = source == 0 && search::uses_furbooru(theme_index);
            let wildlife_search = source == 0 && search::uses_inaturalist(theme_index);
            let source_label = if source == 1 {
                "Pinterest"
            } else if gallery_search {
                search::GALLERY_PROVIDERS
            } else if wildlife_search {
                "iNaturalist"
            } else {
                "Openverse"
            };
            let gen = reset_search_runtime(&runtime);
            {
                let mut rt = runtime.lock().unwrap();
                rt.stage = if source == 1 {
                    "Поиск в Pinterest API…".to_string()
                } else if gallery_search {
                    format!("Поиск иллюстраций по теме «{theme_label}» в Furbooru, e621 и Derpibooru…")
                } else if wildlife_search {
                    format!("Поиск фотографий по теме «{theme_label}» в iNaturalist…")
                } else {
                    "Поиск в Openverse (при дневном лимите — резерв Wikimedia Commons)…"
                        .to_string()
                };
            }
            ui.set_search_loading(true);
            ui.set_search_loading_more(false);
            ui.set_search_has_more(false);
            ui.set_search_progress("Поиск референсов…".into());
            ui.set_search_selected(-1);
            ui.set_search_results(model(std::iter::empty::<RefCard>()));
            ui.set_search_row_count(0);
            if let Ok(mut g) = store.lock() {
                g.clear();
            }
            *session.lock().unwrap() = None;
            ui.set_search_message(
                format!("Ищем референсы: {source_label} · тема «{theme_label}»…").into(),
            );
            set_status(
                &ui,
                format!("Ищем референсы по палитре: {source_label} · тема «{theme_label}»"),
            );
            let weak = w.clone();
            let store2 = store.clone();
            let runtime2 = runtime.clone();
            let session2 = session.clone();
            std::thread::spawn(move || {
                let res: anyhow::Result<ProcessedPage> = (|| {
                    let outcome = match token_for_search.as_deref() {
                        Some(tok) => search::fetch_pinterest_first(
                            tok,
                            &colors,
                            &keywords,
                            theme_index,
                        )?,
                        None => search::fetch_first_page(&colors, &keywords, theme_index, mode, || {
                            runtime_is_current(&runtime2, gen)
                        })?,
                    };
                    let outcome = search::gather_candidates(outcome, None, |cursor| {
                        search::fetch_next_page(cursor, token_for_search.as_deref(), &colors, &keywords, theme_index, || runtime_is_current(&runtime2, gen))
                    });
                    if !runtime_is_current(&runtime2, gen) {
                        return Err(anyhow::anyhow!("__cancelled__"));
                    }
                    Ok(process_search_page(
                        outcome,
                        PageQuery {
                            colors: &colors,
                            mode,
                            theme_index,
                            prefs,
                            tags: &tags,
                            min_score,
                        },
                        &runtime2,
                        gen,
                    ))
                })();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    let still_current = {
                        let rt = runtime2.lock().unwrap();
                        !rt.cancel && rt.generation == gen
                    };
                    if !still_current {
                        return;
                    }
                    ui.set_search_loading(false);
                    ui.set_search_progress("".into());
                    match res {
                        Ok(page) => {
                            let ProcessedPage {
                                results,
                                total,
                                raw_count,
                                themed_count,
                                provider,
                                note,
                                next,
                                rejected,
                                reject_reasons,
                            } = page;
                            let n = results.len();
                            let at_limit = n >= MAX_SEARCH_RESULTS && next.is_some();
                            let has_more = next.is_some() && !at_limit;
                            {
                                let mut g = store2.lock().unwrap();
                                *g = results;
                                let cards: Vec<RefCard> = g
                                    .iter()
                                    .enumerate()
                                    .map(|(i, r)| ref_card(i, r))
                                    .collect();
                                if let Some(first) = g.first() {
                                    set_ref_selected(&ui, first, 0);
                                } else {
                                    ui.set_search_selected(-1);
                                }
                                ui.set_search_results(model(cards.into_iter()));
                                ui.set_search_row_count(g.len().div_ceil(2) as i32);
                            }
                            ui.set_search_has_more(has_more);
                            *session2.lock().unwrap() = Some(SearchSession {
                                prefs,
                                colors: colors.clone(),
                                mode,
                                keywords: raw_keywords.clone(),
                                tags: tags.clone(),
                                min_score,
                                theme_index,
                                source,
                                token_version,
                                theme_label: theme_label.clone(),
                                provider: provider.clone(),
                                note: note.clone(),
                                cursor: next.filter(|_| has_more),
                            });
                            if n == 0 {
                                let msg = if raw_count == 0 && gallery_search {
                                    format!("{provider}: по теме «{theme_label}» нет иллюстраций по этим словам. Попробуйте сократить запрос или очистите поле.")
                                } else if raw_count == 0 {
                                    format!(
                                        "{provider}: по теме «{theme_label}» ничего не найдено. Попробуйте тему «Все», другие ключевые слова или более общий запрос."
                                    )
                                } else if themed_count == 0 {
                                    format!(
                                        "{provider}: найдено {total}, но результаты не подошли под тему «{theme_label}» или отсеяны фильтрами (мемы, иконки, шкуры, пейзажи). Попробуйте другую тему или ключевые слова."
                                    )
                                } else if rejected > 0 {
                                    let hint = if mode == search::ColorMode::Object {
                                        "Для поиска с фоном выберите «Цвета сцены»."
                                    } else {
                                        "Попробуйте другую тему или палитру."
                                    };
                                    format!("{provider}: подходящих карточек нет ({reject_reasons}). {hint}")
                                } else {
                                    format!(
                                        "{provider}: подходящие референсы есть, но не удалось загрузить превью. Проверьте интернет и повторите поиск."
                                    )
                                };
                                let msg = if let Some(note) = note { format!("{note} {msg}") } else { msg };
                                if has_more {
                                    ui.set_search_message(
                                        format!("{msg} Можно нажать «Показать ещё».").into(),
                                    );
                                } else {
                                    ui.set_search_message(msg.clone().into());
                                }
                                set_status(&ui, msg);
                            } else {
                                let mut msg = if gallery_search {
                                    format!("{provider}: иллюстрации по теме «{theme_label}», показано {n}.")
                                } else {
                                    format!(
                                    "{provider}: тема «{theme_label}», найдено {total}, показано {n}."
                                    )
                                };
                                if let Some(note) = note {
                                    msg = format!("{note} {msg}");
                                }
                                if rejected > 0 {
                                    msg.push_str(&format!(
                                        " Не вошло в выдачу (фильтры/загрузка): {rejected} ({reject_reasons})."
                                    ));
                                }
                                if at_limit {
                                    msg.push_str(" Достигнут лимит выдачи. Уточните запрос.");
                                } else if !has_more {
                                    msg.push_str(" Больше результатов нет.");
                                }
                                ui.set_search_message(msg.into());
                                set_status(
                                    &ui,
                                    format!(
                                        "Показано {n} референсов: {provider} · {theme_label}"
                                    ),
                                );
                            }
                        }
                        Err(e) => {
                            let msg = format!(
                                "Поиск не удался: {e} Можно изменить тему или запрос и повторить."
                            );
                            ui.set_search_message(msg.clone().into());
                            set_status(&ui, msg);
                        }
                    }
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        let token_state = pinterest_token.clone();
        let token_version_state = pinterest_token_version.clone();
        ui.on_load_more_refs(move || {
            let Some(ui) = w.upgrade() else { return };
            if ui.get_search_loading() || ui.get_search_loading_more() {
                return;
            }
            let Some(sess) = session.lock().unwrap().clone() else {
                return;
            };
            let Some(cursor) = sess.cursor.clone() else {
                ui.set_search_has_more(false);
                ui.set_search_message("Больше результатов нет.".into());
                return;
            };
            // С8: если палитра/тема/ключевые слова/источник или токен изменились,
            // не продолжаем старую сессию «молча» — просим повторить поиск.
            let cur_colors: Vec<Rgb> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
            let cur_kw = ui.get_search_query().trim().to_string();
            let cur_tags = search::parse_tags(&ui.get_search_tags());
            let cur_theme = ui
                .get_search_theme()
                .clamp(0, search::theme_count().saturating_sub(1) as i32)
                as usize;
            let cur_source = if ui.get_search_source() == 1 { 1 } else { 0 };
            if cur_colors != sess.colors || preferences(&ui) != sess.prefs
                || color_mode(&ui) != sess.mode
                || cur_kw != sess.keywords
                || cur_tags != sess.tags
                || search_threshold(&ui) != sess.min_score
                || cur_theme != sess.theme_index
                || cur_source != sess.source
                || token_version_state.load(Ordering::SeqCst) != sess.token_version
            {
                ui.set_search_has_more(false);
                ui.set_search_message(
                    "Параметры поиска изменились — нажмите «Найти» заново для новой порции."
                        .into(),
                );
                return;
            }
            let token_now = if sess.source == 1 {
                token_state.lock().unwrap().clone()
            } else {
                None
            };
            if sess.source == 1 && token_now.is_none() {
                ui.set_search_has_more(false);
                ui.set_search_message(
                    "Токен Pinterest удалён — нажмите «Найти» заново для новой порции.".into(),
                );
                return;
            }
            let gen = reset_search_runtime(&runtime);
            {
                let mut rt = runtime.lock().unwrap();
                rt.stage = "Загрузка следующей порции…".to_string();
            }
            ui.set_search_loading_more(true);
            ui.set_search_progress("Загрузка следующей порции… · обычно 5–10 с".into());
            set_status(
                &ui,
                format!(
                    "Загружаем ещё референсы: {} · {}",
                    sess.provider, sess.theme_label
                ),
            );
            let weak = w.clone();
            let store2 = store.clone();
            let runtime2 = runtime.clone();
            let session2 = session.clone();
            let sess_keywords = effective_keywords(&sess.keywords, &sess.tags);
            std::thread::spawn(move || {
                let res: anyhow::Result<ProcessedPage> = (|| {
                    let fetch = |next: &search::SearchCursor| search::fetch_next_page(
                        next,
                        token_now.as_deref(),
                        &sess.colors,
                        &sess_keywords,
                        sess.theme_index,
                        || runtime_is_current(&runtime2, gen),
                    );
                    let mut outcome = search::gather_candidates(fetch(&cursor)?, Some(&cursor), fetch);
                    // Дубликаты из прошлых порций не требуют повторной загрузки превью.
                    {
                        let g = store2.lock().unwrap();
                        let existing: std::collections::HashSet<String> = g
                            .iter()
                            .flat_map(|r| {
                                [r.hit.id.clone(), r.hit.landing_url.clone(), r.hit.image_url.clone()]
                            })
                            .filter(|s| !s.is_empty())
                            .collect();
                        outcome.hits.retain(|h| {
                            !existing.contains(&h.id)
                                && !existing.contains(&h.image_url)
                                && (h.landing_url.is_empty()
                                    || !existing.contains(&h.landing_url))
                        });
                    }
                    if !runtime_is_current(&runtime2, gen) {
                        return Err(anyhow::anyhow!("__cancelled__"));
                    }
                    Ok(process_search_page(
                        outcome,
                        PageQuery {
                            colors: &sess.colors,
                            mode: sess.mode,
                            theme_index: sess.theme_index,
                            prefs: sess.prefs,
                            tags: &sess.tags,
                            min_score: sess.min_score,
                        },
                        &runtime2,
                        gen,
                    ))
                })();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    let still_current = {
                        let rt = runtime2.lock().unwrap();
                        !rt.cancel && rt.generation == gen
                    };
                    if !still_current {
                        return;
                    }
                    ui.set_search_loading_more(false);
                    ui.set_search_progress("".into());
                    match res {
                        Ok(page) => {
                            let ProcessedPage {
                                results,
                                total,
                                raw_count,
                                themed_count,
                                provider,
                                note,
                                next,
                                rejected,
                                reject_reasons,
                            } = page;
                            let added;
                            let total_shown;
                            {
                                let mut g = store2.lock().unwrap();
                                let existing: std::collections::HashSet<String> =
                                    g.iter().map(|r| r.hit.id.clone()).collect();
                                let before = g.len();
                                g.extend(
                                    results.into_iter()
                                        .filter(|r| !existing.contains(&r.hit.id))
                                        .take(MAX_SEARCH_RESULTS.saturating_sub(before)),
                                );
                                total_shown = g.len();
                                added = total_shown - before;
                                let cards: Vec<RefCard> = g
                                    .iter()
                                    .enumerate()
                                    .map(|(i, r)| ref_card(i, r))
                                    .collect();
                                ui.set_search_results(model(cards.into_iter()));
                                ui.set_search_row_count(g.len().div_ceil(2) as i32);
                                if ui.get_search_selected() < 0 {
                                    if let Some(first) = g.first() {
                                        set_ref_selected(&ui, first, 0);
                                    }
                                }
                            }
                            let at_limit = total_shown >= MAX_SEARCH_RESULTS;
                            let has_next = {
                                let mut s = session2.lock().unwrap();
                                if let Some(sess) = s.as_mut() {
                                    sess.cursor = next.filter(|_| !at_limit);
                                    sess.note.clone_from(&note);
                                    if sess.provider.is_empty() {
                                        sess.provider = provider.clone();
                                    }
                                    sess.cursor.is_some()
                                } else {
                                    false
                                }
                            };
                            ui.set_search_has_more(has_next);
                            let msg = if added > 0 {
                                let _ = total;
                                let mut m = format!(
                                    "{provider}: добавлено ещё {added}, всего показано {total_shown}."
                                );
                                if rejected > 0 {
                                    m.push_str(&format!(
                                        " Не вошло в выдачу: {rejected} ({reject_reasons})."
                                    ));
                                }
                                if at_limit {
                                    m.push_str(" Достигнут лимит выдачи. Уточните запрос.");
                                } else if !has_next {
                                    m.push_str(" Больше результатов нет.");
                                }
                                m
                            } else if raw_count == 0 || themed_count == 0 {
                                if has_next {
                                    "На этой порции не нашлось подходящих карточек; можно нажать «Показать ещё» или изменить тему.".to_string()
                                } else {
                                    "Больше результатов нет.".to_string()
                                }
                            } else {
                                let mut m =
                                    "На этой порции не осталось новых подходящих карточек"
                                        .to_string();
                                if rejected > 0 {
                                    m.push_str(&format!(
                                        " ({reject_reasons})"
                                    ));
                                }
                                if has_next {
                                    m.push_str("; можно нажать «Показать ещё».");
                                } else {
                                    m.push_str(". Больше результатов нет.");
                                }
                                m
                            };
                            let msg = if let Some(note) = note { format!("{note} {msg}") } else { msg };
                            ui.set_search_message(msg.clone().into());
                            set_status(&ui, msg);
                        }
                        Err(e) => {
                            let msg = format!(
                                "Не удалось загрузить ещё: {e} Можно повторить или изменить запрос."
                            );
                            ui.set_search_message(msg.clone().into());
                            set_status(&ui, msg);
                        }
                    }
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        let runtime = search_runtime.clone();
        ui.on_cancel_search(move || {
            let Some(ui) = w.upgrade() else { return };
            cancel_search_runtime(&runtime);
            ui.set_search_loading(false);
            ui.set_search_loading_more(false);
            ui.set_search_progress("".into());
            ui.set_search_message(
                "Поиск отменён. Можно изменить тему или запрос и повторить.".into(),
            );
            set_status(&ui, "Поиск отменён");
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        ui.on_select_ref(move |idx| {
            let Some(ui) = w.upgrade() else { return };
            let guard = store.lock().unwrap();
            if let Some(r) = guard.get(idx as usize) {
                set_ref_selected(&ui, r, idx as usize);
                set_status(
                    &ui,
                    format!("Выбран референс «{}» — {}", r.hit.title, r.hit.license),
                );
            }
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        ui.on_copy_ref_image(move || {
            let Some(ui) = w.upgrade() else { return };
            let selected = ui.get_search_selected();
            let Some((url, title, cached)) = (|| {
                let g = store.lock().ok()?;
                let r = g.get(selected as usize)?;
                Some((
                    r.hit.image_url.clone(),
                    r.hit.title.clone(),
                    r.bytes.clone(),
                ))
            })() else {
                return;
            };
            set_status(&ui, "Скачиваем изображение для копирования…");
            let copy_gen = next_copy_generation();
            let weak = w.clone();
            std::thread::spawn(move || {
                let res: anyhow::Result<image::RgbaImage> = (|| {
                    let bytes = match cached {
                        Some(bytes) => bytes,
                        None => search::download_bytes(&url, 64 * 1024 * 1024, 20)?,
                    };
                    Ok(decode_image_limited(&bytes, "Не удалось распознать изображение")?
                        .to_rgba8())
                })();
                let _ = weak.upgrade_in_event_loop(move |ui| match res {
                    Ok(rgba) => {
                        // С18: позднее завершение не должно перезаписать более свежий буфер.
                        if COPY_GENERATION.load(Ordering::SeqCst) != copy_gen {
                            set_status(
                                &ui,
                                "Буфер обмена уже изменён другим действием — копирование картинки отменено",
                            );
                            return;
                        }
                        match copy_rgba_to_clipboard(&ui,&rgba) {
                            Ok(()) => set_status(
                                &ui,
                                format!("Изображение «{title}» скопировано в буфер обмена"),
                            ),
                            Err(e) => {
                                set_status(&ui, format!("Не удалось скопировать изображение: {e}"))
                            }
                        }
                    }
                    Err(e) => set_status(
                        &ui,
                        format!("Не удалось скачать изображение для копирования: {e}"),
                    ),
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        ui.on_save_ref_image(move || {
            let Some(ui) = w.upgrade() else { return };
            let selected = ui.get_search_selected();
            let Some((url, title, cached)) = (|| {
                let g = store.lock().ok()?;
                let r = g.get(selected as usize)?;
                Some((
                    r.hit.image_url.clone(),
                    r.hit.title.clone(),
                    r.bytes.clone(),
                ))
            })() else {
                return;
            };
            let Some(mut path) = rfd::FileDialog::new()
                .add_filter("Изображение", &["jpg", "jpeg", "png", "webp", "gif", "bmp"])
                .set_file_name(format!("{}.jpg", safe_file_stem(&title)))
                .save_file()
            else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("jpg");
            }
            set_status(&ui, "Сохраняем изображение…");
            let weak = w.clone();
            std::thread::spawn(move || {
                let res = (|| -> anyhow::Result<()> {
                    let bytes = match cached {
                        Some(bytes) => bytes,
                        None => search::download_bytes(&url, 64 * 1024 * 1024, 20)?,
                    };
                    save_image_file(&path, &bytes)
                })();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak.upgrade() else { return };
                    match res {
                        Ok(()) => {
                            set_status(&ui, format!("Изображение сохранено: {}", path.display()))
                        }
                        Err(e) => set_status(&ui, format!("Не удалось сохранить изображение: {e}")),
                    }
                });
            });
        });
    }
    {
        let w = ui.as_weak();
        ui.on_open_ref_source(move || {
            let Some(ui) = w.upgrade() else { return };
            let link = ui.get_ref_link().to_string();
            if link.is_empty() {
                set_status(&ui, "Источник не выбран");
                return;
            }
            match open_external_url(&link) {
                Ok(()) => set_status(&ui, "Источник открыт в браузере"),
                Err(e) => set_status(&ui, format!("Не удалось открыть источник: {e}")),
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_open_pinterest(move || {
            let Some(ui) = w.upgrade() else { return };
            let colors: Vec<Rgb> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
            let keywords = ui.get_search_query().to_string();
            if colors.is_empty() && keywords.trim().is_empty() {
                set_status(
                    &ui,
                    "Соберите палитру или введите ключевые слова для поиска Pinterest в браузере",
                );
                return;
            }
            let theme_index = ui
                .get_search_theme()
                .clamp(0, search::theme_count().saturating_sub(1) as i32)
                as usize;
            let url = search::pinterest_search_url(&colors, &keywords, theme_index);
            match open_external_url(&url) {
                Ok(()) => set_status(&ui, "Pinterest открыт в браузере"),
                Err(e) => set_status(&ui, format!("Не удалось открыть браузер: {e}")),
            }
        });
    }

    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_set_object_colors(move |enabled| {
            let Some(ui) = w.upgrade() else { return };
            if ui.get_object_colors() == enabled {
                return;
            }
            clear_search(&ui, &runtime, &session, &store);
            ui.set_object_colors(enabled);
            set_status(
                &ui,
                if enabled {
                    "Цвета объекта"
                } else {
                    "Цвета сцены"
                },
            );
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_set_search_theme(move |idx| {
            let Some(ui) = w.upgrade() else { return };
            let idx = idx.clamp(0, search::theme_count().saturating_sub(1) as i32);
            if idx == ui.get_search_theme() {
                return;
            }
            let label = search::theme_by_index(idx as usize).label;
            clear_search(&ui, &runtime, &session, &store);
            ui.set_search_theme(idx);
            set_status(&ui, format!("Тема поиска: {}", label));
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_set_search_source(move |src| {
            let Some(ui) = w.upgrade() else { return };
            let src = if src == 1 { 1 } else { 0 };
            if src == ui.get_search_source() {
                return;
            }
            clear_search(&ui, &runtime, &session, &store);
            ui.set_search_source(src);
            set_status(
                &ui,
                if src == 1 {
                    "Источник: Pinterest"
                } else {
                    "Открытый поиск"
                },
            );
        });
    }
    {
        let w = ui.as_weak();
        let state = pinterest_token.clone();
        let version = pinterest_token_version.clone();
        ui.on_save_pinterest_token(move || {
            let Some(ui) = w.upgrade() else { return };
            let token = ui.get_pinterest_token().trim().to_string();
            match search::save_pinterest_token(&token) {
                Ok(()) => {
                    *state.lock().unwrap() = Some(token);
                    version.fetch_add(1, Ordering::SeqCst);
                    ui.invoke_invalidate_search();
                    ui.set_pinterest_has_token(true);
                    ui.set_pinterest_token("".into());
                    ui.set_search_loading(false);
                    ui.set_search_loading_more(false);
                    ui.set_search_has_more(false);
                    ui.set_search_progress("".into());
                    ui.set_search_message(
                        "Токен Pinterest сохранён локально. Нажмите «Найти в Pinterest».".into(),
                    );
                    set_status(&ui, "Токен Pinterest сохранён локально");
                }
                Err(e) => {
                    ui.set_search_message(format!("Не удалось сохранить токен: {e}").into());
                    set_status(&ui, format!("Не удалось сохранить токен Pinterest: {e}"));
                }
            }
        });
    }
    {
        let w = ui.as_weak();
        let state = pinterest_token.clone();
        let version = pinterest_token_version.clone();
        ui.on_clear_pinterest_token(move || {
            let Some(ui) = w.upgrade() else { return };
            if let Err(e) = search::clear_pinterest_token() {
                let msg = format!("Не удалось удалить токен Pinterest: {e}");
                ui.set_search_message(msg.clone().into());
                set_status(&ui, msg);
                return;
            }
            *state.lock().unwrap() = None;
            version.fetch_add(1, Ordering::SeqCst);
            ui.invoke_invalidate_search();
            ui.set_pinterest_has_token(false);
            ui.set_pinterest_token("".into());
            ui.set_search_loading(false);
            ui.set_search_loading_more(false);
            ui.set_search_has_more(false);
            ui.set_search_progress("".into());
            ui.set_search_message(
                "Токен Pinterest удалён. Для API нужен новый токен (pins:read).".into(),
            );
            set_status(&ui, "Токен Pinterest удалён");
        });
    }
    {
        let w = ui.as_weak();
        let store = ref_results.clone();
        let runtime = search_runtime.clone();
        let session = search_session.clone();
        ui.on_paste_ref_from_clipboard(move || {
            enum ClipJob {
                Bytes(Vec<u8>, Option<String>),
                Path(PathBuf, Option<String>),
                Url(String, Option<String>),
            }
            let Some(ui) = w.upgrade() else { return };
            if ui.get_search_loading() || ui.get_search_loading_more() {
                return;
            }
            let target: Vec<Rgb> = ui.get_palette().iter().map(|s| rgb(&s)).collect();
            let mode = color_mode(&ui);
            let prefs = preferences(&ui);
            let mut detail = String::new();
            let mut job: Option<ClipJob> = None;
            #[cfg(windows)]
            {
                use dropdata::DropContent;
                if let Some((content, link)) = drop_target::read_clipboard() {
                    job = match content {
                        DropContent::Files(files) => files
                            .first()
                            .map(|p| ClipJob::Path(PathBuf::from(p), link)),
                        DropContent::Bytes(b) => Some(ClipJob::Bytes(b, link)),
                        DropContent::Url(u) => Some(ClipJob::Url(u, link)),
                        DropContent::Unsupported(d) => {
                            detail = d;
                            None
                        }
                    };
                }
            }
            if job.is_none() {
                if let Ok(img) = clipboard_image() {
                    let mut bytes = Vec::new();
                    if image::DynamicImage::ImageRgba8(img)
                        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
                        .is_ok()
                    {
                        job = Some(ClipJob::Bytes(bytes, None));
                    }
                }
            }
            let Some(job) = job else {
                let msg = if detail.is_empty() {
                    "В буфере обмена нет картинки для референса. Скопируйте изображение (например, в Pinterest правой кнопкой → «Копировать изображение») и повторите.".to_string()
                } else {
                    format!("В буфере обмена нет картинки для референса (найдено: {detail}). Скопируйте изображение и повторите.")
                };
                ui.set_search_message(msg.clone().into());
                set_status(&ui, msg);
                return;
            };
            let gen = reset_search_runtime(&runtime);
            {
                let mut rt = runtime.lock().unwrap();
                rt.stage = "Чтение картинки из буфера…".to_string();
            }
            ui.set_search_loading(true);
            ui.set_search_loading_more(false);
            ui.set_search_progress("Чтение картинки из буфера… · обычно 2–5 с".into());
            ui.set_search_message("Читаем картинку из буфера…".into());
            set_status(&ui, "Добавляем референс из буфера…");
            let weak = w.clone();
            let store2 = store.clone();
            let session2 = session.clone();
            let runtime2 = runtime.clone();
            std::thread::spawn(move || {
                let res: anyhow::Result<RefResult> = (|| {
                    let (bytes, link) = match job {
                        ClipJob::Bytes(b, l) => (b, l),
                        ClipJob::Path(p, l) => (
                            std::fs::read(&p)
                                .with_context(|| format!("Не удалось прочитать {}", p.display()))?,
                            l,
                        ),
                        ClipJob::Url(u, l) => (fetch_image_bytes(&u)?, l),
                    };
                    let img = image::load_from_memory(&bytes)
                        .context("Не удалось распознать изображение (поддерживаются PNG, JPEG, WebP, GIF, BMP)")?
                        .to_rgba8();
                    manual_ref_result(&img, bytes, link, &target, mode, prefs)
                })();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    // В7: поздний/отменённый результат вставки не должен менять новую выдачу.
                    if !runtime_is_current(&runtime2, gen) {
                        return;
                    }
                    ui.set_search_loading(false);
                    ui.set_search_progress("".into());
                    {
                        let mut rt = runtime2.lock().unwrap();
                        rt.started = None;
                    }
                    match res {
                        Ok(r) => {
                            {
                                let mut g = store2.lock().unwrap();
                                g.insert(0, r);
                                // С12/В11: не копим оригиналы ручных вставок без предела.
                                for old in g.iter_mut().skip(8) {
                                    old.bytes = None;
                                }
                                if g.len() > MAX_SEARCH_RESULTS {
                                    g.truncate(MAX_SEARCH_RESULTS);
                                }
                                let cards: Vec<RefCard> =
                                    g.iter().enumerate().map(|(i, r)| ref_card(i, r)).collect();
                                if let Some(first) = g.first() {
                                    set_ref_selected(&ui, first, 0);
                                }
                                ui.set_search_row_count(g.len().div_ceil(2) as i32);
                                ui.set_search_results(model(cards.into_iter()));
                            }
                            *session2.lock().unwrap() = None;
                            ui.set_search_has_more(false);
                            ui.set_search_message(
                                "Референс из буфера добавлен: палитра извлечена, доступны копирование, сохранение, избранное и перенос в рабочую палитру."
                                    .into(),
                            );
                            set_status(&ui, "Референс из буфера добавлен");
                        }
                        Err(e) => {
                            // Ошибка вставки не должна лишать прежнюю выдачу курсора/сессии.
                            let msg = format!("Не удалось добавить референс из буфера: {e}");
                            ui.set_search_message(msg.clone().into());
                            set_status(&ui, msg);
                        }
                    }
                });
            });
        });
    }

    // Свой OLE drop-target: файлы, PNG/CF_DIB, HTML/URL браузера.
    #[cfg(windows)]
    let _drop_timer = {
        let (drop_tx, drop_rx) = std::sync::mpsc::channel::<drop_target::DropEvent>();
        let weak_drop = ui.as_weak();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(70),
            move || {
                if let Some(ui) = weak_drop.upgrade() {
                    while let Ok(event) = drop_rx.try_recv() {
                        match event {
                            drop_target::DropEvent::Hover(on) => ui.set_dragging(on),
                            drop_target::DropEvent::Drop(content) => handle_drop(&ui, content),
                        }
                    }
                }
            },
        );
        let weak_reg = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(200), move || {
            if let Some(ui) = weak_reg.upgrade() {
                let tx = drop_tx.clone();
                ui.window().with_winit_window(move |window| {
                    use slint::winit_030::winit::raw_window_handle::{
                        HasWindowHandle, RawWindowHandle,
                    };
                    let raw = match window.window_handle().map(|h| h.as_raw()) {
                        Ok(RawWindowHandle::Win32(w)) => w.hwnd.get(),
                        _ => {
                            log_migration_error("Не удалось получить HWND для drag-and-drop");
                            return;
                        }
                    };
                    if let Err(e) = drop_target::register(raw, tx) {
                        log_migration_error(&format!(
                            "Не удалось зарегистрировать drag-and-drop: {e}"
                        ));
                    }
                });
            }
        });
        timer
    };

    // Большая иконка панели задач и Alt-Tab: winit ставит её отдельно от иконки окна.
    let weak_icon = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(120), move || {
        let Some(ui) = weak_icon.upgrade() else {
            return;
        };
        let Ok(img) = image::load_from_memory(include_bytes!("../assets/app-icon.png")) else {
            return;
        };
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width(), rgba.height());
        if let Ok(icon) = slint::winit_030::winit::window::Icon::from_rgba(rgba.into_raw(), w, h) {
            #[cfg(windows)]
            {
                use slint::winit_030::winit::platform::windows::WindowExtWindows;
                ui.window()
                    .with_winit_window(move |window| window.set_taskbar_icon(Some(icon)));
            }
            #[cfg(not(windows))]
            {
                let _ = (ui, icon);
            }
        }
    });

    // Таймер работает в потоке интерфейса, где разрешён доступ к Weak<AppWindow>.
    let weak = ui.as_weak();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        if weak
            .upgrade()
            .is_some_and(|ui| !ui.get_update_busy() && ui.get_update_text().is_empty())
        {
            start_check(weak, pending, true);
        }
    });
    ui.run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anatomy_clip_time_wraps_loops_and_clamps_ends() {
        assert!((anatomy_clip_time(2.25, 2.0, true) - 0.25).abs() < 1e-5);
        assert!((anatomy_clip_time(-0.25, 2.0, true) - 1.75).abs() < 1e-5);
        assert_eq!(anatomy_clip_time(3.0, 2.0, false), 2.0);
        assert_eq!(anatomy_clip_time(-1.0, 2.0, false), 0.0);
        assert_eq!(anatomy_time_label(0.5, 2.0), "0.50 / 2.00 с · кадр 12");
    }

    #[test]
    fn pipette_picks_opaque_pixel_and_skips_transparent() {
        let mut img = image::RgbaImage::from_pixel(4, 2, image::Rgba([30, 120, 200, 255]));
        img.put_pixel(3, 1, image::Rgba([10, 20, 30, 0]));
        let dyn_img = image::DynamicImage::ImageRgba8(img);
        let point = |x1: f32, y1: f32| Region {
            x1,
            y1,
            x2: x1,
            y2: y1,
        };
        assert_eq!(
            pick_pixel_hex(&dyn_img, &point(0.1, 0.1)),
            Some("#1E78C8".to_string())
        );
        assert_eq!(pick_pixel_hex(&dyn_img, &point(0.99, 0.99)), None);
        assert_eq!(
            pick_pixel_hex(&dyn_img, &point(-1.0, 0.1)),
            Some("#1E78C8".to_string())
        );
    }

    #[test]
    fn editor_keeps_locked_colors_and_precise_wheel_coordinates() {
        use slint::platform::{
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
            Platform, WindowAdapter,
        };
        struct Memory;
        impl Platform for Memory {
            fn create_window_adapter(
                &self,
            ) -> Result<std::rc::Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
            }
        }
        slint::platform::set_platform(Box::new(Memory)).unwrap();
        let ui = AppWindow::new().unwrap();
        setup_editor(&ui);
        assert!(ui.get_can_search());
        ui.set_search_source(1);
        assert!(!ui.get_can_search());
        ui.set_pinterest_has_token(true);
        assert!(ui.get_can_search());
        ui.set_search_loading_more(true);
        assert!(!ui.get_can_search());
        ui.set_search_loading_more(false);
        ui.set_search_source(0);
        ui.set_pinterest_has_token(false);
        show_extracted(
            &ui,
            vec![extract::Dominant {
                color: Rgb::new(1, 2, 3),
                share: 0.0002,
            }],
            1,
        );
        assert_eq!(ui.get_extracted().row_data(0).unwrap().share, "< 0,1 %");
        let preset = ui.get_preview();
        for i in 0..3 {
            ui.invoke_toggle_lock(i);
        }
        ui.invoke_generate(1);
        let preview = ui.get_preview();
        assert_eq!(preview.colors.iter().filter(|c| c.locked).count(), 2);
        assert_eq!(
            preview.colors.row_data(0).unwrap().hex,
            preset.colors.row_data(0).unwrap().hex
        );
        assert!(preset.colors.iter().all(|c| !c.locked));
        ui.invoke_apply_list(preview.colors);
        assert_eq!(ui.get_page(), 1);
        ui.set_page(2);
        ui.set_search_selected(0);
        ui.set_search_has_more(true);
        let runtime = Arc::new(Mutex::new(SearchRuntimeState::default()));
        let generation = reset_search_runtime(&runtime);
        let pending = runtime.clone();
        let weak = ui.as_weak();
        ui.on_invalidate_search(move || {
            clear_search(
                &weak.upgrade().unwrap(),
                &pending,
                &Mutex::default(),
                &Mutex::default(),
            )
        });
        let before: Vec<_> = ui.get_palette().iter().map(|s| s.hex).collect();
        ui.invoke_apply_list(preset.colors);
        assert_eq!(ui.get_page(), 2);
        assert_eq!(ui.get_search_selected(), -1);
        assert!(!ui.get_search_has_more() && !runtime_is_current(&runtime, generation));
        ui.invoke_undo_palette();
        assert_eq!(
            ui.get_palette().iter().map(|s| s.hex).collect::<Vec<_>>(),
            before
        );
        ui.invoke_apply_list(ModelRc::default());
        assert_eq!(ui.get_palette().row_count(), 0);
        assert!(!ui.get_can_search());
        ui.invoke_undo_palette();
        assert_eq!(
            ui.get_palette().iter().map(|s| s.hex).collect::<Vec<_>>(),
            before
        );
        ui.invoke_set_hsv(45., 0.4, 0.);
        ui.invoke_pick_wheel(0., -50.5, 100., false);
        assert_eq!(ui.get_hex_text(), "#000000");
        assert!(ui.get_status().contains("#000000"));
        assert_eq!((ui.get_hue(), ui.get_sat()), (270., 0.505));
        ui.invoke_edit_color("HSL".into(), "120 100 50".into());
        ui.invoke_edit_color("HEX".into(), "bad!".into());
        assert_eq!(ui.get_hex_text(), "#00FF00");
        assert!(ui.get_status().contains("HEX"));

        // Комплект гармонии следует за базовым цветом и выбранной схемой.
        ui.invoke_select_scheme(5);
        assert_eq!(ui.get_scheme(), 5);
        ui.invoke_edit_color("HEX".into(), "#FF0000".into());
        assert_eq!(ui.get_scheme_colors().row_count(), 4);
        assert_eq!(ui.get_scheme_colors().row_data(0).unwrap().hex, "#FF0000");
        assert!(ui.get_scheme_link_path().ends_with('Z'));
        assert_eq!(ui.get_scheme_spoke_path().matches("M 180 180").count(), 4);

        // Клик по маркеру комплементарного цвета делает его базовым.
        ui.invoke_select_scheme(0);
        ui.invoke_edit_color("HEX".into(), "#FF0000".into());
        ui.invoke_pick_wheel(-100., 0., 100., true);
        assert_eq!(ui.get_hex_text(), "#00FFFF");
        assert_eq!(ui.get_scheme_colors().row_count(), 2);
    }

    #[test]
    fn scheme_paths_connect_markers() {
        let c = |hue: f32, sat: f32| Swatch {
            hue,
            sat,
            ..Default::default()
        };
        let (link, spokes) = scheme_paths(&[c(0., 1.), c(180., 1.)]);
        assert_eq!(spokes.matches("M 180 180").count(), 2);
        assert!(link.ends_with(" Z"));
        assert!(link.contains("L"));
        let (empty, _) = scheme_paths(&[c(0., 1.)]);
        assert!(empty.is_empty());
    }

    #[test]
    fn export_has_hex_and_does_not_overwrite_files() {
        let path = std::env::temp_dir().join(format!("arronax-export-{}.json", std::process::id()));
        let colors = model([Rgb::new(1, 2, 3)].into_iter().map(swatch));
        write_export_titled(&path, "Из изображения", &colors).unwrap();
        assert!(write_export_titled(&path, "x", &ModelRc::default()).is_err());
        let data: PaletteData = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(data.colors, ["#010203"]);
        // Повторный экспорт в тот же файл заменяет его после подтверждения в диалоге.
        write_export_titled(&path, "Новое имя", &colors).unwrap();
        let data: PaletteData = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(data.name, "Новое имя");
        let lib = palette::palettes_path();
        assert!(write_export_titled(&lib, "x", &colors).is_err());
        assert!(write_export_titled(&collections::path(), "x", &colors).is_err());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn adding_harmony_is_atomic_at_limit() {
        let mut colors: Vec<_> = (0..7).map(|i| Rgb::new(i, 0, 0)).collect();
        let old = colors.clone();
        let extra = [Rgb::new(20, 0, 0), Rgb::new(21, 0, 0)];
        assert!(append_colors(&mut colors, &extra).is_err());
        assert_eq!(colors, old);
        append_colors(&mut colors, &[extra[0], extra[0], old[0]]).unwrap();
        assert_eq!(colors.len(), 8);
    }

    #[test]
    fn favorites_are_added_once_and_survive_reload() {
        let mut items = vec![PaletteData::from_rgb("Закат", &[])];
        let colors = [Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)];
        let msg = add_favorite(&mut items, "Закат", &colors).unwrap();
        assert_eq!(msg, "«Закат 1» добавлено в избранное");
        assert_eq!(items.len(), 2);
        let dup = add_favorite(&mut items, "Другое имя", &colors).unwrap();
        assert!(dup.contains("уже в избранном"));
        assert_eq!(items.len(), 2);
        let other = [Rgb::new(9, 9, 9)];
        assert_eq!(
            add_favorite(&mut items, "", &other).unwrap(),
            "«Моя палитра 1» добавлено в избранное"
        );
        assert!(add_favorite(&mut items, "Пусто", &[]).is_err());
        let path = std::env::temp_dir().join(format!("arronax-fav-{}.json", std::process::id()));
        palette::save_all(&path, &items).unwrap();
        assert_eq!(palette::load_saved(&path).unwrap(), items);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn clipboard_rgba_is_validated_and_analyzed() {
        // Два пикселя: красный и синий; проверяем общий конвейер вставки из буфера.
        let bytes = vec![255, 0, 0, 255, 0, 0, 255, 255];
        let img = image_from_rgba(2, 1, bytes).unwrap();
        let (preview, samples, colors) =
            analyze_image(&image::DynamicImage::ImageRgba8(img), 2).unwrap();
        assert_eq!((preview.width(), preview.height()), (2, 1));
        assert_eq!(samples.len(), 2);
        assert_eq!(colors.len(), 2);
        assert!(image_from_rgba(2, 1, vec![0; 4]).is_err());
        assert!(image_from_rgba(0, 0, Vec::new()).is_err());
        let transparent = image_from_rgba(1, 1, vec![0, 0, 0, 0]).unwrap();
        assert!(analyze_image(&image::DynamicImage::ImageRgba8(transparent), 2).is_err());
    }

    #[test]
    fn export_uses_title_and_refuses_bad_extension() {
        let path =
            std::env::temp_dir().join(format!("arronax-export-title-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let colors = model([Rgb::new(10, 20, 30)].into_iter().map(swatch));
        write_export_titled(&path, "Моё избранное", &colors).unwrap();
        let data: PaletteData = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(data.name, "Моё избранное");
        assert_eq!(data.colors, ["#0A141E"]);
        assert!(write_export_titled(std::path::Path::new("bad.txt"), "x", &colors).is_err());
        std::fs::remove_file(path).unwrap();
        assert_eq!(export_file_name("Моя палитра 1"), "Моя_палитра_1.json");
        assert_eq!(export_file_name("  "), "palette.json");
    }

    #[test]
    fn saves_do_not_reuse_names() {
        let saved = [
            PaletteData::from_rgb("Закат", &[]),
            PaletteData::from_rgb("Моя палитра 1", &[]),
        ];
        assert_eq!(unique_name("Закат", &saved), "Закат 1");
        assert_eq!(unique_name("", &saved), "Моя палитра 2");
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn image_save_checks_format_and_converts_to_jpeg() {
        let dir = std::env::temp_dir().join(format!(
            "arronax-save-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 30, 40, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let jpg = dir.join("ref.jpg");
        save_image_file(&jpg, &png).unwrap();
        let saved = std::fs::read(&jpg).unwrap();
        assert!(
            saved.starts_with(b"\xFF\xD8"),
            "PNG must be converted for .jpg"
        );
        assert!(image::load_from_memory(&saved).is_ok());
        // HTML с кодом 200/мусор не должен сохраняться как картинка.
        let bad = dir.join("bad.png");
        assert!(save_image_file(&bad, b"<html>error</html>").is_err());
        assert!(!bad.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn uncertain_manual_reference_keeps_original_and_shows_no_object_score() {
        let img = image::RgbaImage::from_pixel(100, 100, image::Rgba([200, 30, 40, 255]));
        let result = manual_ref_result(
            &img,
            vec![1, 2],
            None,
            &[Rgb::new(200, 30, 40)],
            search::ColorMode::Object,
            search::Preferences::default(),
        )
        .unwrap();
        assert_eq!(displayed_score(&result), -1);
        assert_eq!(result.bytes, Some(vec![1, 2]));
        assert!(!result.hit.palette.is_empty());
    }

    #[test]
    fn region_maps_reverse_drag_edges_and_original_pixels() {
        let a = Region {
            x1: 0.75,
            x2: 0.25,
            y1: 1.0,
            y2: 0.0,
        };
        assert_eq!(pixel_bounds(&a, (4000, 1600)), (1000, 0, 2000, 1600));
        let p = Region {
            x1: 1.0,
            x2: 1.0,
            y1: 1.0,
            y2: 1.0,
        };
        assert_eq!(pixel_bounds(&p, (3, 10)), (2, 9, 1, 1));
    }

    #[test]
    fn runtime_generation_isolates_cancelled_and_new_tasks() {
        let rt = Arc::new(Mutex::new(SearchRuntimeState::default()));
        let g1 = reset_search_runtime(&rt);
        assert!(runtime_is_current(&rt, g1));
        cancel_search_runtime(&rt);
        assert!(!runtime_is_current(&rt, g1));
        let g2 = reset_search_runtime(&rt);
        assert!(runtime_is_current(&rt, g2));
        assert!(!runtime_is_current(&rt, g1));
        assert!(g2 > g1);
    }
}
