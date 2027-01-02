//! 3D-анатомия: иерархия костей, позы, клипы и программный рендер скелета.
//!
//! Рендер не зависит от GUI: на вход подаются JSON-риг и кадр камеры/позы, на выходе —
//! RGBA-картинка и карта видимых костей для выбора мышью.

use serde::Deserialize;
use std::path::Path;
#[cfg(test)]
mod audit;
mod surface;
use surface::{build_mesh, Head, HeadMesh, Shape};

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Rig {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub source: String,
    pub bones: Vec<Bone>,
    #[serde(default)]
    head: Option<Head>,
    #[serde(default)]
    view: Option<[f32; 2]>,
    #[serde(default)]
    patagium: bool,
    #[serde(skip)]
    head_mesh: Option<HeadMesh>,
    #[serde(default)]
    pub muscles: Vec<Muscle>,
    #[serde(default)]
    pub animations: Vec<Animation>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Bone {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    /// Смещение сустава относительно сустава родителя в локальных осях родителя (метры).
    #[serde(default)]
    pub offset: [f32; 3],
    /// Длина кости вдоль локальной оси Y.
    #[serde(default)]
    pub length: f32,
    #[serde(default = "default_radius")]
    pub radius: f32,
    /// Размах поперечного и высота остистого отростка в радиусах тела позвонка.
    #[serde(default)]
    processes: Option<[f32; 2]>,
    #[serde(default)]
    shape: Shape,
    /// Две управляющие точки кривой Безье в локальных осях.
    #[serde(default)]
    curve: Option<[[f32; 3]; 2]>,
    /// Другой конец рёберного хряща следует за грудиной или соседним ребром.
    #[serde(default)]
    insertion: Option<(String, [f32; 3])>,
    /// Базовая ориентация относительно родителя, градусы XYZ.
    #[serde(default)]
    pub rest: [f32; 3],
}

fn default_radius() -> f32 {
    0.03
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Muscle {
    /// Кость, к которой привязана мышца.
    pub bone: String,
    #[serde(default)]
    pub name: String,
    /// Для протяжённых мышц каждое сечение следует за своей костью.
    #[serde(default)]
    sections: Vec<(String, [f32; 3], f32, f32)>,
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default = "default_radii")]
    pub radii: [f32; 3],
    #[serde(default)]
    insertion: Option<(String, [f32; 3])>,
    #[serde(default)]
    tendon: bool,
    #[serde(default)]
    pad: bool,
    #[serde(default)]
    pub rest: [f32; 3],
}

fn default_radii() -> [f32; 3] {
    [0.08, 0.12, 0.08]
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Animation {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_duration")]
    pub duration: f32,
    #[serde(default)]
    pub r#loop: bool,
    #[serde(default)]
    pub tracks: Vec<Track>,
    #[serde(default)]
    translation: Vec<[f32; 4]>,
    #[serde(skip)]
    frame: std::sync::Arc<std::sync::OnceLock<Vec<Vec3>>>,
    #[serde(default)]
    smooth: bool,
}

fn default_duration() -> f32 {
    1.0
}

/// Кадры трека: `[время_сек, rx, ry, rz]` — добавка к базовой ориентации кости в градусах.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Track {
    pub bone: String,
    #[serde(default)]
    pub frames: Vec<[f32; 4]>,
}

/// Поза: для каждой кости добавка к rest-ориентации (градусы XYZ).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    pub rotations: Vec<[f32; 3]>,
    clip: Option<usize>,
    translation: Vec3,
}

impl Pose {
    pub fn for_rig(rig: &Rig) -> Self {
        Self {
            rotations: vec![[0.0; 3]; rig.bones.len()],
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layer {
    Skeleton,
    Muscles,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 68.0,
            pitch: 12.0,
            zoom: 1.0,
        }
    }
}

impl Rig {
    pub fn camera(&self) -> Camera {
        match self.view {
            Some([yaw, pitch]) => Camera {
                yaw,
                pitch,
                zoom: 1.,
            },
            None => Camera::default(),
        }
    }

    pub fn bone_index(&self, id: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.id == id)
    }

    pub fn bone_label(&self, index: usize) -> String {
        let bone = &self.bones[index];
        if bone.name.is_empty() {
            bone.id.clone()
        } else {
            bone.name.clone()
        }
    }

    /// Поза из анимации на момент `time` секунд. Неизвестные кости пропускаются.
    pub fn sample_animation(&self, index: usize, time: f32) -> Pose {
        let mut pose = Pose::for_rig(self);
        let Some(anim) = self.animations.get(index) else {
            return pose;
        };
        pose.clip = Some(index);
        let duration = anim.duration.max(0.001);
        let t = if anim.r#loop {
            time.rem_euclid(duration)
        } else {
            time.clamp(0.0, duration)
        };
        let smooth = anim.smooth && anim.r#loop;
        if let Some(offset) = sample_frames(&anim.translation, t, smooth) {
            pose.translation = offset.into();
        }
        for track in &anim.tracks {
            let Some(bone) = self.bone_index(&track.bone) else {
                continue;
            };
            let Some(rot) = sample_frames(&track.frames, t, smooth) else {
                continue;
            };
            pose.rotations[bone] = rot;
        }
        pose
    }
}

fn sample_frames(frames: &[[f32; 4]], t: f32, smooth: bool) -> Option<[f32; 3]> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 {
        return Some(frames[0][1..4].try_into().unwrap());
    }
    let mut prev = frames[0];
    for (j, &next) in frames[1..].iter().enumerate() {
        if t <= next[0] {
            let span = (next[0] - prev[0]).max(0.0001);
            let k = ((t - prev[0]) / span).clamp(0.0, 1.0);
            let mut out = [0.0; 3];
            for i in 0..3 {
                let (a, b) = (prev[i + 1], next[i + 1]);
                out[i] = if smooth && frames.len() > 2 {
                    // Циклический сплайн Катмулла — Рома. Последний ключ повторяет первый.
                    let n = frames.len() - 1;
                    let p = frames[(j + n - 1) % n][i + 1];
                    let q = frames[(j + 2) % n][i + 1];
                    a + (b - a) * k * k * (3. - 2. * k)
                        + 0.5 * k * (1. - k) * ((b - p) * (1. - k) - (q - a) * k)
                } else {
                    a + (b - a) * k
                };
            }
            return Some(out);
        }
        prev = next;
    }
    Some(frames[frames.len() - 1][1..4].try_into().unwrap())
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Vec3(f32, f32, f32);

impl Vec3 {
    fn add(self, o: Self) -> Self {
        Self(self.0 + o.0, self.1 + o.1, self.2 + o.2)
    }
    fn sub(self, o: Self) -> Self {
        Self(self.0 - o.0, self.1 - o.1, self.2 - o.2)
    }
    fn mul(self, k: f32) -> Self {
        Self(self.0 * k, self.1 * k, self.2 * k)
    }
    fn dot(self, o: Self) -> f32 {
        self.0 * o.0 + self.1 * o.1 + self.2 * o.2
    }
    fn cross(self, o: Self) -> Self {
        Self(
            self.1 * o.2 - self.2 * o.1,
            self.2 * o.0 - self.0 * o.2,
            self.0 * o.1 - self.1 * o.0,
        )
    }
    fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    fn norm(self) -> Self {
        let l = self.len();
        if l < 1e-6 {
            Self(0.0, 1.0, 0.0)
        } else {
            self.mul(1.0 / l)
        }
    }
}

/// Матрица 3×3 (строки) + позиция.
#[derive(Clone, Copy, Debug)]
struct Xf {
    r: [[f32; 3]; 3],
    p: Vec3,
}

fn rot_x(a: f32) -> [[f32; 3]; 3] {
    let (s, c) = a.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
fn rot_y(a: f32) -> [[f32; 3]; 3] {
    let (s, c) = a.to_radians().sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
fn rot_z(a: f32) -> [[f32; 3]; 3] {
    let (s, c) = a.to_radians().sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}
fn mat_mul(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}
fn transpose(m: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|i| m.map(|row| row[i]))
}
fn mat_vec(m: [[f32; 3]; 3], v: Vec3) -> Vec3 {
    Vec3(
        m[0][0] * v.0 + m[0][1] * v.1 + m[0][2] * v.2,
        m[1][0] * v.0 + m[1][1] * v.1 + m[1][2] * v.2,
        m[2][0] * v.0 + m[2][1] * v.1 + m[2][2] * v.2,
    )
}
fn euler(r: [f32; 3]) -> [[f32; 3]; 3] {
    mat_mul(rot_z(r[2]), mat_mul(rot_y(r[1]), rot_x(r[0])))
}
fn xf_mul(parent: Xf, local_r: [[f32; 3]; 3], local_p: Vec3) -> Xf {
    Xf {
        r: mat_mul(parent.r, local_r),
        p: parent.p.add(mat_vec(parent.r, local_p)),
    }
}
fn xf_point(xf: Xf, p: Vec3) -> Vec3 {
    xf.p.add(mat_vec(xf.r, p))
}

fn world_transforms(rig: &Rig, pose: &Pose) -> Vec<Xf> {
    let mut out = vec![
        Xf {
            r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            p: Vec3(0.0, 0.0, 0.0),
        };
        rig.bones.len()
    ];
    let identity = Xf {
        r: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        p: pose.translation,
    };
    for (i, bone) in rig.bones.iter().enumerate() {
        let parent = bone
            .parent
            .as_deref()
            .and_then(|id| rig.bone_index(id))
            .filter(|&p| p != i)
            .map(|p| out[p])
            .unwrap_or(identity);
        let delta = pose.rotations.get(i).copied().unwrap_or([0.0; 3]);
        let r = euler([
            bone.rest[0] + delta[0],
            bone.rest[1] + delta[1],
            bone.rest[2] + delta[2],
        ]);
        out[i] = xf_mul(
            parent,
            r,
            Vec3(bone.offset[0], bone.offset[1], bone.offset[2]),
        );
    }
    out
}

impl From<[f32; 3]> for Vec3 {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self(x, y, z)
    }
}

impl Xf {
    fn local(self, p: Vec3) -> Vec3 {
        let v = p.sub(self.p);
        let [x, y, z] = self.r;
        Vec3::from(x)
            .mul(v.0)
            .add(Vec3::from(y).mul(v.1))
            .add(Vec3::from(z).mul(v.2))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Material {
    Solid([f32; 3]),
    // Коэффициент затенения в каждой вершине внутренней стенки.
    Cavity([f32; 3]),
    Muscle { color: [f32; 3], uv: [f32; 3] },
}

#[cfg_attr(test, derive(Clone))]
struct Tri {
    p: [Vec3; 3],
    n: [Vec3; 3],
    material: Material,
    bone: usize,
}

struct View {
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    scale: f32,
    offset: Vec3,
}

fn camera_basis(camera: Camera) -> (Vec3, Vec3, Vec3) {
    let (sy, cy) = camera.yaw.to_radians().sin_cos();
    let (sp, cp) = camera.pitch.to_radians().sin_cos();
    let forward = Vec3(-sy * cp, -sp, -cy * cp);
    let right = Vec3(cy, 0., -sy);
    let up = right.cross(forward);
    (right, up, forward)
}

impl View {
    /// Рамка по всем вершинам всех поверхностей: заметный запас со всех сторон,
    /// поэтому крылья, рога, перепонки и хвост не обрезаются при повороте.
    fn fit<'a>(points: impl Iterator<Item = &'a Vec3>, camera: Camera, size: [u32; 2]) -> Self {
        let (right, up, forward) = camera_basis(camera);
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for p in points {
            for (i, v) in [p.dot(right), -p.dot(up)].into_iter().enumerate() {
                min[i] = min[i].min(v);
                max[i] = max[i].max(v);
            }
        }
        if !min[0].is_finite() {
            min = [-1.0; 2];
            max = [1.0; 2];
        }
        // С каждой стороны 24 px плюс 15 % проекции модели.
        let [w, h] = size.map(|n| n as f32);
        let scale = ((w - 48.) / (max[0] - min[0]).max(0.1))
            .min((h - 48.) / (max[1] - min[1]).max(0.1))
            * camera.zoom.clamp(0.5, 4.)
            / 1.30;
        let offset = Vec3(
            w * 0.5 - (max[0] + min[0]) * 0.5 * scale,
            h * 0.5 - (max[1] + min[1]) * 0.5 * scale,
            0.,
        );
        Self {
            right,
            up,
            forward,
            scale,
            offset,
        }
    }

    // Кэш общий для запросов фонового рендера. Углы малых боксов
    // ограничивают все вершины группы треугольников при любом ракурсе.
    fn for_pose(rig: &Rig, pose: &Pose, tris: &[Tri], camera: Camera, size: [u32; 2]) -> Self {
        if let Some((index, clip)) = pose
            .clip
            .and_then(|i| rig.animations.get(i).map(|c| (i, c)))
        {
            let points = clip.frame.get_or_init(|| {
                let mut points = Vec::new();
                for step in 0..12 {
                    let sample = rig.sample_animation(index, clip.duration * step as f32 / 12.);
                    let world = world_transforms(rig, &sample);
                    let (mesh, _) = build_mesh(rig, &world);
                    for part in mesh.chunk_by(|a, b| a.bone == b.bone) {
                        for group in part.chunks(48) {
                            let mut lo = group[0].p[0];
                            let mut hi = lo;
                            for p in group.iter().flat_map(|t| t.p) {
                                lo = Vec3(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
                                hi = Vec3(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
                            }
                            for x in [lo.0, hi.0] {
                                for y in [lo.1, hi.1] {
                                    points.extend([Vec3(x, y, lo.2), Vec3(x, y, hi.2)]);
                                }
                            }
                        }
                    }
                }
                points
            });
            let mut view = Self::fit(points.iter(), camera, size);
            // Запас между отсчётами. Ручная поза поверх клипа может
            // выходить даже за общий объём движения.
            let center = Vec3(size[0] as f32 * 0.5, size[1] as f32 * 0.5, 0.);
            view.scale *= 0.96;
            view.offset = center.add(view.offset.sub(center).mul(0.96));
            let limit = |half: f32| (half - 24.) / 1.30 * camera.zoom.clamp(0.5, 4.);
            let vertices = tris.iter().flat_map(|t| t.p.iter());
            if vertices.clone().any(|&p| {
                let v = view.project(p).sub(center);
                v.0.abs() > limit(center.0) || v.1.abs() > limit(center.1)
            }) {
                return Self::fit(points.iter().chain(vertices), camera, size);
            }
            return view;
        }
        Self::fit(tris.iter().flat_map(|t| t.p.iter()), camera, size)
    }
    fn project(&self, p: Vec3) -> Vec3 {
        Vec3(
            p.dot(self.right) * self.scale,
            -p.dot(self.up) * self.scale,
            p.dot(self.forward),
        )
        .add(self.offset)
    }
}

pub struct Frame {
    pub image: image::RgbaImage,
    owners: Vec<usize>,
}

impl Frame {
    // Пока рендер догоняет ресайз, Slint центрирует старый кадр
    // в новом прямоугольнике (image-fit: contain).
    pub fn pick_viewport(&self, nx: f32, ny: f32, viewport: [u32; 2]) -> Option<usize> {
        let [w, h] = viewport.map(|n| n as f32);
        let sx = w / self.image.width() as f32;
        let sy = h / self.image.height() as f32;
        let scale = sx.min(sy);
        if scale <= 0. {
            return None;
        }
        self.pick((nx - 0.5) * sx / scale + 0.5, (ny - 0.5) * sy / scale + 0.5)
    }

    /// Берём видимую поверхность именно из показанного кадра, включая движение.
    fn pick(&self, nx: f32, ny: f32) -> Option<usize> {
        if !(0.0..1.0).contains(&nx) || !(0.0..1.0).contains(&ny) {
            return None;
        }
        let (w, h) = (self.image.width() as i32, self.image.height() as i32);
        let (x, y) = ((nx * w as f32) as i32, (ny * h as f32) as i32);
        let mut best = None;
        for dy in -5..=5 {
            for dx in -5..=5 {
                if (0..w).contains(&(x + dx)) && (0..h).contains(&(y + dy)) {
                    let i = self.owners[((y + dy) * w + x + dx) as usize];
                    let dist = dx * dx + dy * dy;
                    if i != usize::MAX && best.is_none_or(|(d, _)| dist < d) {
                        best = Some((dist, i))
                    }
                }
            }
        }
        best.map(|(_, i)| i)
    }
}

/// Программный рендер кадра. Размер задаёт рабочая область Slint.
pub fn render(
    rig: &Rig,
    pose: &Pose,
    camera: Camera,
    layer: Layer,
    selected: Option<usize>,
    size: [u32; 2],
) -> Frame {
    let ratio = (size[0].max(size[1]) as f32 / 2560.).max(1.);
    let size = size.map(|v| ((v as f32 / ratio).round() as u32).max(64));
    let world = world_transforms(rig, pose);
    // Рамка одна для всех слоёв: по полному набору поверхностей, иначе переключение
    // «Скелет / Мышцы / Вместе» сдвигало бы модель и ломало выбор кости по кадру.
    let (tris, split) = build_mesh(rig, &world);
    let view = View::for_pose(rig, pose, &tris, camera, size);
    rasterize(rig, &tris, split, &view, layer, selected, size)
}

fn rasterize(
    rig: &Rig,
    tris: &[Tri],
    split: usize,
    view: &View,
    layer: Layer,
    selected: Option<usize>,
    size: [u32; 2],
) -> Frame {
    let [width, height] = size;
    let count = (width * height) as usize;
    let mut image = image::RgbaImage::from_pixel(width, height, image::Rgba([24, 26, 31, 255]));
    let mut depth = vec![f32::INFINITY; count];
    let mut owners = vec![usize::MAX; count];
    let light = view
        .up
        .mul(0.75)
        .sub(view.right.mul(0.45))
        .sub(view.forward.mul(0.65))
        .norm();
    let half_vector = light.sub(view.forward).norm();
    let mut skeleton = None;
    for (index, tri) in tris.iter().enumerate() {
        if index == split && layer == Layer::Skeleton {
            break;
        }
        if layer == Layer::Muscles
            && index < split
            && !matches!(
                rig.bones[tri.bone].shape,
                Shape::Head | Shape::Claw | Shape::Hoof
            )
        {
            continue;
        }
        if index == split && layer == Layer::Both {
            skeleton = Some(image.clone());
        }
        let [Vec3(sx0, sy0, z0), Vec3(sx1, sy1, z1), Vec3(sx2, sy2, z2)] =
            tri.p.map(|p| view.project(p));
        let area = (sx1 - sx0) * (sy2 - sy0) - (sx2 - sx0) * (sy1 - sy0);
        if area.abs() < 0.001 {
            continue;
        }
        let min_x = sx0.min(sx1).min(sx2).ceil() as i32;
        let max_x = sx0.max(sx1).max(sx2).floor() as i32;
        let min_y = sy0.min(sy1).min(sy2).ceil() as i32;
        let max_y = sy0.max(sy1).max(sy2).floor() as i32;
        if max_x < min_x || max_y < min_y {
            continue;
        }
        let (base, shade) = match tri.material {
            Material::Cavity(shade) => (surface::IVORY, shade),
            Material::Solid(c) | Material::Muscle { color: c, .. } => (c, [1.; 3]),
        };
        let color = if selected == Some(tri.bone) && (index < split || layer == Layer::Muscles) {
            surface::ACCENT
        } else {
            base
        };
        let inv_area = 1. / area;
        let gloss = if matches!(tri.material, Material::Muscle { .. }) {
            0.18
        } else {
            0.075
        };
        let [s0, s1, s2] = std::array::from_fn(|i| {
            let n = tri.n[i];
            let dot = n.dot(view.forward);
            // У силуэта плавно меняем сторону двустороннего освещения.
            let n = n.mul((-dot * 6.).clamp(-1., 1.));
            shade[i]
                * (0.34
                    + 0.64 * (n.dot(light) + 0.12).max(0.)
                    + gloss * n.dot(half_vector).max(0.).powi(22)
                    + 0.16 * (1. - dot.abs()).powi(3))
        });
        for y in min_y.max(0)..=max_y.min(height as i32 - 1) {
            for x in min_x.max(0)..=max_x.min(width as i32 - 1) {
                let px = x as f32;
                let py = y as f32;
                let w0 = ((sx1 - px) * (sy2 - py) - (sx2 - px) * (sy1 - py)) * inv_area;
                let w1 = ((sx2 - px) * (sy0 - py) - (sx0 - px) * (sy2 - py)) * inv_area;
                let w2 = 1. - w0 - w1;
                if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                    continue;
                }
                let z = w0 * z0 + w1 * z1 + w2 * z2;
                let idx = (y * width as i32 + x) as usize;
                if z >= depth[idx] {
                    continue;
                }
                depth[idx] = z;
                let mut sh = (w0 * s0 + w1 * s1 + w2 * s2) * 255.;
                if let Material::Muscle { uv: [a, b, c], .. } = tri.material {
                    let u = (w0 * a + w1 * b + w2 * c) * std::f32::consts::TAU;
                    sh *= 1. + 0.033 * (u * 3.).sin() + 0.017 * (u * 5.).cos();
                }
                let mut color = color.map(|v| v * sh);
                // В смешанном слое только ближайшая мышца просвечивает один раз.
                let mut visible_bone = false;
                if let Some(base) = &skeleton {
                    let p = base.get_pixel(x as u32, y as u32);
                    visible_bone = p[0] != 24 || p[1] != 26 || p[2] != 31;
                    if visible_bone {
                        for k in 0..3 {
                            color[k] = 0.22 * color[k] + 0.78 * p[k] as f32
                        }
                    } else {
                        color = color.map(|v| v * 0.8);
                    }
                }
                if !visible_bone {
                    owners[idx] = tri.bone;
                }
                let [r, g, b] = color.map(|c| c as u8);
                image.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, 255]));
            }
        }
    }
    // Короткие контактные тени у перекрывающихся поверхностей.
    let stride = width as usize;
    for (i, p) in image.pixels_mut().enumerate() {
        if owners[i] == usize::MAX
            || i < stride * 3
            || i + stride * 3 >= count
            || i % stride < 3
            || i % stride + 3 >= stride
        {
            continue;
        }
        let mut shade = 1.;
        for j in [
            i - 3,
            i + 3,
            i - 3 * stride,
            i + 3 * stride,
            i - 2 * stride - 2,
            i - 2 * stride + 2,
        ] {
            let gap = (depth[i] - depth[j]) * view.scale;
            if (2.5..28.).contains(&gap) {
                shade -= 0.061 * ((gap - 2.5) / 4.).min(1.) * ((28. - gap) / 8.).min(1.);
            }
        }
        for c in &mut p.0[..3] {
            *c = (*c as f32 * shade) as u8
        }
    }
    Frame { image, owners }
}

/// Загружает риги из `assets/anatomy/<id>/meta.json` (отсортировано по имени).
pub fn load_rigs(dir: &Path) -> Vec<Rig> {
    let mut rigs = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return rigs;
    };
    for entry in entries.flatten() {
        let path = entry.path().join("meta.json");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match serde_json::from_str::<Rig>(&text) {
            Ok(mut rig) => {
                if let Some(head) = &rig.head {
                    let models = dir.parent().unwrap_or(dir).join("skull-search/models");
                    match head.bind(&rig, &models) {
                        Ok(mesh) => rig.head_mesh = Some(mesh),
                        Err(e) => eprintln!("anatomy: {}: {e}", rig.id),
                    }
                }
                rigs.push(rig);
            }
            Err(e) => eprintln!("anatomy: {}: {e}", path.display()),
        }
    }
    rigs.sort_by(|a, b| a.name.cmp(&b.name));
    rigs
}

// Время опоры в 32-х долях цикла и начало контакта для ЗЛ, ПЛ, ЗП, ПП.
#[cfg(test)]
const GAITS: [(&str, usize, [usize; 4]); 2] =
    [("walk", 20, [0, 8, 16, 24]), ("trot", 14, [0, 16, 16, 0])];

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Rig {
        serde_json::from_str(
            r#"{
              "id":"demo","name":"Демо",
              "bones":[
                {"id":"root","name":"Корень","offset":[0,0.2,0]},
                {"id":"spine","name":"Позвоночник","parent":"root","offset":[0,0.4,0],"length":0.8,"radius":0.05,"rest":[0,0,90]},
                {"id":"neck","name":"Шея","parent":"spine","offset":[0,0.8,0],"length":0.5,"radius":0.035,"rest":[-25,0,0]}
              ],
              "muscles":[
                {"bone":"spine","name":"Мышца","offset":[0,0.4,0],"radii":[0.12,0.35,0.12]}
              ],
              "animations":[
                {"id":"wave","name":"Волна","duration":2.0,"loop":true,
                 "tracks":[{"bone":"neck","frames":[[0,0,0,0],[1,20,0,0],[2,0,0,0]]}]}
              ]
            }"#,
        )
        .unwrap()
    }

    #[test]
    fn forward_kinematics_and_animation_sampling_work() {
        let rig = demo();
        let pose = rig.sample_animation(0, 0.5);
        let neck = rig.bone_index("neck").unwrap();
        assert!((pose.rotations[neck][0] - 10.0).abs() < 0.01);
        let looped = rig.sample_animation(0, 2.5);
        assert!((looped.rotations[neck][0] - 10.0).abs() < 0.01);
        let world = world_transforms(&rig, &Pose::for_rig(&rig));
        let spine = world[rig.bone_index("spine").unwrap()];
        let neck_xf = world[rig.bone_index("neck").unwrap()];
        assert!(spine.p.1 > 0.5);
        assert!(
            neck_xf.p.sub(spine.p).len() > 0.5,
            "шея должна быть прикреплена к концу позвоночника"
        );
        let bent = world_transforms(&rig, &rig.sample_animation(0, 1.0));
        let neck_index = rig.bone_index("neck").unwrap();
        let tip = |w: &[Xf]| xf_point(w[neck_index], Vec3(0.0, rig.bones[neck_index].length, 0.0));
        assert!(
            tip(&bent).sub(tip(&world)).len() > 0.01,
            "анимация меняет положение кости"
        );
    }

    #[test]
    fn render_draws_skeleton_muscles_and_selection() {
        let rig = demo();
        let pose = Pose::for_rig(&rig);
        let skeleton = render(
            &rig,
            &pose,
            Camera::default(),
            Layer::Skeleton,
            None,
            [200; 2],
        )
        .image;
        let muscles = render(
            &rig,
            &pose,
            Camera::default(),
            Layer::Muscles,
            None,
            [200; 2],
        )
        .image;
        assert_eq!(skeleton.dimensions(), (200, 200));
        let lit = |img: &image::RgbaImage| {
            img.pixels()
                .filter(|p| p[0] > 80 || p[1] > 80 || p[2] > 80)
                .count()
        };
        assert!(lit(&skeleton) > 50, "скелет должен быть виден");
        assert!(lit(&muscles) > 50, "мышцы должны быть видны");
        let selected = render(
            &rig,
            &pose,
            Camera::default(),
            Layer::Skeleton,
            rig.bone_index("neck"),
            [200; 2],
        )
        .image;
        let accent = |img: &image::RgbaImage| {
            img.pixels()
                .filter(|p| p[1] > p[0].saturating_add(20) && p[1] > 140)
                .count()
        };
        assert!(accent(&skeleton) < accent(&selected));
    }

    #[test]
    fn bundled_animals_have_connected_rigs_and_looping_motion() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if !path.is_dir() || path.ends_with("demo") {
                continue;
            }
            let text = std::fs::read_to_string(path.join("meta.json")).unwrap();
            let rig: Rig = serde_json::from_str(&text).unwrap();
            assert!(path.ends_with(&rig.id));
            let mut ids = std::collections::HashSet::new();
            for (i, bone) in rig.bones.iter().enumerate() {
                // World transforms are computed in file order.
                assert_eq!(bone.parent.is_none(), i == 0, "{}", bone.id);
                if let Some(parent) = &bone.parent {
                    assert!(ids.contains(parent), "{}", bone.id);
                }
                assert!(ids.insert(bone.id.clone()) && bone.length > 0. && bone.radius > 0.);
            }
            assert!(!rig.muscles.is_empty() && rig.animations.len() >= 2);
            for muscle in &rig.muscles {
                assert!(ids.contains(&muscle.bone) && muscle.radii.iter().all(|r| *r > 0.));
            }
            for (i, clip) in rig.animations.iter().enumerate() {
                assert!(clip.r#loop && clip.duration > 0. && !clip.tracks.is_empty());
                let mut animated = std::collections::HashSet::new();
                for track in &clip.tracks {
                    assert!(animated.insert(&track.bone), "{} {}", clip.id, track.bone);
                    let frames = &track.frames;
                    assert!(ids.contains(&track.bone) && frames.len() >= 3);
                    assert!(frames.windows(2).all(|pair| pair[0][0] < pair[1][0]));
                    let last = frames.last().unwrap();
                    assert_eq!((frames[0][0], last[0]), (0., clip.duration));
                    assert_eq!(frames[0][1..], last[1..]);
                }
                assert_ne!(
                    rig.sample_animation(i, 0.),
                    rig.sample_animation(i, clip.duration / 4.)
                );
            }
            let pose = Pose::for_rig(&rig);
            for layer in [Layer::Skeleton, Layer::Muscles] {
                let img = render(&rig, &pose, Camera::default(), layer, None, [160; 2]).image;
                assert!(
                    img.pixels().filter(|p| p[0] > 80).count() > 50,
                    "{}",
                    rig.id
                );
            }
        }
    }

    #[test]
    fn planted_feet_follow_the_ground_between_keys() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
        let rigs = load_rigs(&dir);
        for (id, foot) in [("horse", "hoof"), ("dog", "toe3")] {
            let rig = rigs.iter().find(|r| r.id == id).unwrap();
            for (name, stance, starts) in GAITS {
                let i = rig.animations.iter().position(|a| a.id == name).unwrap();
                for (limb, start) in ["HL", "FL", "HR", "FR"].into_iter().zip(starts) {
                    let j = rig.bone_index(&format!("{foot}.{limb}")).unwrap();
                    let tip = |phase: f32| {
                        let time = (start as f32 + phase) / 32. * rig.animations[i].duration;
                        let world = world_transforms(rig, &rig.sample_animation(i, time));
                        xf_point(world[j], Vec3(0., rig.bones[j].length, 0.))
                    };
                    let a = tip(0.);
                    let travel = a.2 - tip(stance as f32).2;
                    assert!(travel > 0.15 && tip((stance + 32) as f32 * 0.5).1 > a.1 + 0.02);
                    for step in 0..=stance * 2 {
                        let t = step as f32 / 2.;
                        let expected = a.sub(Vec3(0., 0., travel * t / stance as f32));
                        let error = tip(t).sub(expected).len();
                        assert!(error < 0.003, "{id} {name} {limb} {t}: {error}");
                    }
                }
            }
        }
    }

    #[test]
    fn crawl_wave_and_wing_joints_follow_their_chains() {
        let rigs = load_rigs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy"));
        let snake = rigs.iter().find(|r| r.id == "snake").unwrap();
        let crawl = snake
            .animations
            .iter()
            .position(|c| c.id == "crawl")
            .unwrap();
        let heading = |bone: &str, phase: f32| {
            let pose = snake.sample_animation(crawl, phase * snake.animations[crawl].duration);
            world_transforms(snake, &pose)[snake.bone_index(bone).unwrap()].r[0][1]
        };
        // Волна проходит 75 позвонков за цикл от головы к хвосту.
        for t in [0., 0.25, 0.5, 0.75] {
            assert!((heading("v85", t) - heading("v60", t + 1. / 3.)).abs() < 0.01);
        }
        assert!((heading("v85", 0.) - heading("v85", 0.5)).abs() > 0.5);
        for rig in rigs.iter().filter(|r| r.patagium) {
            let flight = rig
                .animations
                .iter()
                .position(|c| c.id == "flight")
                .unwrap();
            for step in 0..16 {
                let pose = rig
                    .sample_animation(flight, rig.animations[flight].duration * step as f32 / 16.);
                let world = world_transforms(rig, &pose);
                for side in ["L", "R"] {
                    let index = |part: &str| rig.bone_index(&format!("{part}.{side}")).unwrap();
                    let radius = index("radius");
                    let wrist = xf_point(world[radius], Vec3(0., rig.bones[radius].length, 0.));
                    for finger in 2..=5 {
                        let root = index(&format!("digit{finger}_0"));
                        assert!(world[root].p.sub(wrist).len() < 0.0001);
                        let tip = world[index(&format!("digit{finger}_2"))].p;
                        assert!(tip.0 * wrist.0 > 0.);
                    }
                }
            }
        }
    }

    #[test]
    fn clips_fit_the_initial_view_and_loop_smoothly() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
        for rig in load_rigs(&dir).iter().filter(|r| r.id != "demo") {
            for (i, clip) in rig.animations.iter().enumerate() {
                let sample = rig.sample_animation(i, 0.);
                let (tris, _) = build_mesh(rig, &world_transforms(rig, &sample));
                let view = View::for_pose(rig, &sample, &tris, rig.camera(), [620; 2]);
                for step in 0..32 {
                    let pose = rig.sample_animation(i, clip.duration * step as f32 / 32.);
                    let world = world_transforms(rig, &pose);
                    for (xf, b) in world.into_iter().zip(&rig.bones) {
                        let p = xf_point(xf, Vec3(0., b.length, 0.));
                        let Vec3(x, y, _) = view.project(p);
                        assert!(
                            (0.0..620.).contains(&x) && (0.0..620.).contains(&y),
                            "{} {} {} {step}: {x} {y}",
                            rig.id,
                            clip.id,
                            b.id
                        );
                        if b.id.starts_with("toe") || b.id.starts_with("hoof") {
                            assert!(p.1 >= 0., "{} {} {} {step}", rig.id, clip.id, b.id);
                        }
                    }
                }
                let near = rig.sample_animation(i, clip.duration - 0.0001);
                let start = rig.sample_animation(i, 0.);
                assert!(near.translation.sub(start.translation).len() < 0.001);
                for (a, b) in near.rotations.iter().zip(start.rotations.iter()) {
                    for k in 0..3 {
                        assert!((a[k] - b[k]).abs() < 0.2, "{} {}", rig.id, clip.id);
                    }
                }
            }
        }
    }

    #[test]
    fn fantasy_skulls_and_full_body_stay_inside_frame_at_all_angles() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
        let rigs = load_rigs(&dir);
        for id in ["dragon", "wyvern"] {
            let rig = rigs.iter().find(|r| r.id == id).unwrap();
            let head = rig.head_mesh.as_ref().unwrap();
            assert!(
                head.materials
                    .iter()
                    .any(|m| matches!(m, Material::Cavity(s) if s.contains(&0.25))),
                "{id}: нет глубины глазниц/ноздрей"
            );
            let check = |pose: &Pose, camera: Camera, layer| {
                let frame = render(rig, pose, camera, layer, None, [320; 2]);
                let mut edge = 320;
                for (x, y, p) in frame.image.enumerate_pixels() {
                    if p.0 != [24, 26, 31, 255] {
                        edge = edge.min(x).min(y).min(319 - x).min(319 - y);
                    }
                }
                // (320 - 48) / 1.3 ≈ 209, по 55 пикселей с каждой стороны.
                assert!(
                    (54..160).contains(&edge),
                    "{id} {camera:?} {layer:?} {edge}"
                );
            };
            for yaw in (0..360).step_by(45) {
                for pitch in [-85., -25., 15., 85.] {
                    let camera = Camera {
                        yaw: yaw as f32,
                        pitch,
                        zoom: 1.,
                    };
                    for layer in [Layer::Skeleton, Layer::Muscles, Layer::Both] {
                        check(&Pose::default(), camera, layer);
                    }
                }
            }
            for (i, clip) in rig.animations.iter().enumerate() {
                let mut previous = None;
                for step in 0..8 {
                    let mut sample =
                        rig.sample_animation(i, clip.duration * (step as f32 + 0.5) / 8.);
                    let camera = rig.camera();
                    let (mesh, _) = build_mesh(rig, &world_transforms(rig, &sample));
                    let view = View::for_pose(rig, &sample, &mesh, camera, [320; 2]);
                    assert_eq!(
                        *previous.get_or_insert((view.scale, view.offset)),
                        (view.scale, view.offset)
                    );
                    check(&sample, camera, Layer::Both);
                    sample.rotations[rig.bone_index("wing.L").unwrap()][2] += 75.;
                    check(&sample, camera, Layer::Both);
                }
            }
        }
    }

    #[test]
    fn loaded_skull_is_pickable_in_both_layers_and_survives_png_export() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
        let rigs = load_rigs(&dir);
        let horse = rigs.iter().find(|r| r.id == "horse").unwrap();
        let skull = horse.bone_index("skull").unwrap();
        let pose = horse.sample_animation(2, 0.31);
        let skeleton = render(
            horse,
            &pose,
            horse.camera(),
            Layer::Skeleton,
            None,
            [320; 2],
        );
        let both = render(horse, &pose, horse.camera(), Layer::Both, None, [320; 2]);
        let highlighted = render(
            horse,
            &pose,
            horse.camera(),
            Layer::Both,
            Some(skull),
            [320; 2],
        );
        assert_eq!(highlighted.owners, both.owners);
        assert_ne!(highlighted.image, both.image);
        let mut hits = 0;
        for (i, &owner) in skeleton.owners.iter().enumerate() {
            if owner == skull {
                hits += 1;
                assert_eq!(
                    both.pick((i % 320) as f32 / 320., (i / 320) as f32 / 320.),
                    Some(skull)
                );
            }
        }
        assert!(hits > 100);
        assert_ne!(skeleton.image, both.image);
        let mut bytes = std::io::Cursor::new(Vec::new());
        both.image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        assert_eq!(
            image::load_from_memory(bytes.get_ref())
                .unwrap()
                .into_rgba8(),
            both.image
        );
    }

    #[test]
    fn hoof_and_paw_surfaces_are_visible_and_pickable_from_below() {
        let rigs = load_rigs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy"));
        let camera = Camera {
            yaw: 0.,
            pitch: -85.,
            zoom: 1.,
        };
        for (id, part) in [("horse", "hoof"), ("dog", "toe3")] {
            let rig = rigs.iter().find(|r| r.id == id).unwrap();
            let frame = render(
                rig,
                &Pose::default(),
                camera,
                Layer::Muscles,
                None,
                [620; 2],
            );
            for leg in ["FL", "FR", "HL", "HR"] {
                let i = rig.bone_index(&format!("{part}.{leg}")).unwrap();
                let mut hits = frame.owners.iter().enumerate().filter(|(_, b)| **b == i);
                let (p, _) = hits.next().expect("опорная поверхность видна снизу");
                assert!(hits.count() > 10, "{id} {leg}");
                let xy = |v: usize| (v as f32 + 0.5) / 620.;
                assert_eq!(frame.pick(xy(p % 620), xy(p / 620)), Some(i));
            }
        }
    }

    #[test]
    fn picking_finds_bones_under_cursor() {
        let rig = demo();
        let pose = Pose::for_rig(&rig);
        let frame = render(&rig, &pose, Camera::default(), Layer::Both, None, [620; 2]);
        let mut picked = std::collections::HashSet::new();
        for y in 0..24 {
            for x in 0..24 {
                if let Some(index) = frame.pick((x as f32 + 0.5) / 24.0, (y as f32 + 0.5) / 24.0) {
                    picked.insert(index);
                }
            }
        }
        assert!(picked.contains(&rig.bone_index("spine").unwrap()));
        assert!(picked.len() >= 2);
        assert_eq!(frame.pick(0.001, 0.001), None);
    }
}
#[test]
#[ignore = "Записывает контрольные PNG в target/anatomy-preview"]
fn anatomy_snapshot() {
    let output = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/anatomy-preview");
    std::fs::create_dir_all(&output).unwrap();
    for rig in load_rigs(Path::new("assets/anatomy"))
        .iter()
        .filter(|r| r.id != "demo")
    {
        if std::env::var_os("AUDIT").is_some() || rig.patagium {
            audit_views(rig, &output);
            for [w, h] in [[894, 414], [694, 374], [834, 502]] {
                render(
                    rig,
                    &Pose::default(),
                    rig.camera(),
                    Layer::Both,
                    None,
                    [w, h],
                )
                .image
                .save(output.join(format!("{}-{w}x{h}.png", rig.id)))
                .unwrap();
            }
        }
        let mut canvas = image::RgbaImage::new(1240, 620);
        for (j, layer) in [Layer::Skeleton, Layer::Muscles].into_iter().enumerate() {
            let now = std::time::Instant::now();
            let img = render(rig, &Pose::default(), rig.camera(), layer, None, [620; 2]).image;
            println!("{} {:?} {:?}", rig.id, layer, now.elapsed());
            image::imageops::replace(&mut canvas, &img, j as i64 * 620, 0);
        }
        canvas.save(output.join(format!("{}.png", rig.id))).unwrap();
        if std::env::var("CLIPS").is_ok() {
            let mut sheet = image::RgbaImage::new(1280, 320 * rig.animations.len() as u32);
            for (i, clip) in rig.animations.iter().enumerate() {
                for k in 0..4 {
                    let img = render(
                        rig,
                        &rig.sample_animation(i, k as f32 * clip.duration / 4.),
                        rig.camera(),
                        Layer::Both,
                        None,
                        [320; 2],
                    )
                    .image;
                    image::imageops::replace(&mut sheet, &img, k * 320, i as i64 * 320);
                }
            }
            sheet
                .save(output.join(format!("{}clips.png", rig.id)))
                .unwrap();
        }
    }
}

#[cfg(test)]
fn audit_views(rig: &Rig, output: &Path) {
    let world = world_transforms(rig, &Pose::default());
    let (tris, split) = build_mesh(rig, &world);
    // Изолированные проекции без перекрытия хвостом, ногами и крыльями.
    let mut pelvis: Vec<_> = tris[..split]
        .iter()
        .filter(|t| {
            let id = rig.bones[t.bone].id.as_str();
            if rig.id == "snake" {
                return surface::is_spur(&rig.bones[t.bone])
                    || id
                        .trim_start_matches("rib")
                        .trim_start_matches('v')
                        .split('.')
                        .next()
                        .and_then(|n| n.parse::<usize>().ok())
                        .is_some_and(|n| (23..=35).contains(&n));
            }
            id == "sacrum" || surface::is_pelvis(&rig.bones[t.bone])
        })
        .cloned()
        .collect();
    if rig.id == "snake" {
        // Хвост изогнут. Смотрим вдоль оси v28 и сохраняем наклон рёбер.
        let axis = world[rig.bone_index("v28").unwrap()];
        let basis = mat_mul(rot_x(90.), transpose(axis.r));
        for t in &mut pelvis {
            t.p = t.p.map(|p| mat_vec(basis, p.sub(axis.p)));
            t.n = t.n.map(|n| mat_vec(basis, n));
        }
    }
    for (name, yaw, pitch) in [
        ("side", 90., 0.),
        ("top", 0., 90.),
        ("bottom", 0., -90.),
        ("rear", 180., 0.),
    ] {
        let cam = Camera {
            yaw,
            pitch,
            zoom: 1.,
        };
        let view = View::fit(pelvis.iter().flat_map(|t| t.p.iter()), cam, [720; 2]);
        rasterize(
            rig,
            &pelvis,
            pelvis.len(),
            &view,
            Layer::Skeleton,
            None,
            [720; 2],
        )
        .image
        .save(output.join(format!("{}-pelvis-{name}.png", rig.id)))
        .unwrap();
    }
    if rig.patagium {
        let i = rig
            .animations
            .iter()
            .position(|a| a.id == "flight")
            .unwrap();
        let mut sheet = image::RgbaImage::new(1920, 4 * 360);
        for k in 0..8 {
            let pose = rig.sample_animation(i, rig.animations[i].duration * k as f32 / 8.);
            for (j, pitch) in [8., 76.].into_iter().enumerate() {
                let cam = Camera {
                    yaw: 0.,
                    pitch,
                    zoom: 1.,
                };
                let frame = render(rig, &pose, cam, Layer::Both, None, [480, 360]);
                image::imageops::replace(
                    &mut sheet,
                    &frame.image,
                    480 * (k % 4),
                    360 * (k / 4 + 2 * j as i64),
                );
            }
        }
        sheet
            .save(output.join(format!("{}-flight.png", rig.id)))
            .unwrap();
    }
    let mut views = vec![
        ("side", 90., 0., ""),
        ("front", 0., 0., ""),
        ("top", 90., 90., ""),
        ("head", 78., 12., "skull"),
        ("head-side", 90., 0., "skull"),
        ("head-front", 0., 0., "skull"),
        ("head-top", 90., 90., "skull"),
        ("head-palate", 90., -73., "skull"),
        ("head-bottom", 90., -90., "skull"),
    ];
    if rig.id == "snake" {
        views.extend([
            ("tail", 90., 55., "v9"),
            ("ribs", 50., 10., "v60"),
            ("jaw", 10., -50., "jaw.L"),
        ]);
    } else {
        views.extend([
            ("pelvis", 125., 32., "ilium.L"),
            (
                "tail",
                76.,
                8.,
                if rig.patagium { "tail14" } else { "tail9" },
            ),
        ]);
        if rig.patagium {
            views.extend([
                ("foot", 45., 18., "hindtoe1.L"),
                ("wing", 50., 33., "girdle.L"),
                ("wrist", 90., 40., "carpus.L"),
            ]);
        } else {
            views.extend([
                ("foot", 74., 5., "pastern.FL"),
                ("elbow", 67., 5., "radius.FL"),
                (
                    "paw",
                    10.,
                    35.,
                    if rig.id == "dog" {
                        "toe3.HL"
                    } else {
                        "pastern.HL"
                    },
                ),
                ("knee", 97., 12., "tibia.HL"),
                ("hock", 52., 16., "calcaneus.L"),
            ]);
        }
    }
    for (name, yaw, pitch, mut focus) in views {
        if !(rig.patagium && name.starts_with("head")) && std::env::var_os("AUDIT").is_none() {
            continue;
        }
        if rig.id == "dog" && name == "foot" {
            focus = "toe3.FL";
        }
        let size = if focus.is_empty() {
            900
        } else if rig.patagium && focus == "skull" {
            960
        } else {
            460
        };
        let mut view = View::fit(
            tris.iter().flat_map(|t| t.p.iter()),
            Camera {
                yaw,
                pitch,
                zoom: 1.,
            },
            [size; 2],
        );
        if !focus.is_empty() {
            let i = rig.bone_index(focus).unwrap();
            let b = &rig.bones[i];
            let center = if focus == "skull" {
                xf_point(
                    world[i],
                    Vec3(
                        0.,
                        b.length * if rig.patagium { 0.32 } else { 0.43 },
                        if rig.id == "horse" { 0.21 } else { 0. },
                    ),
                )
            } else {
                xf_point(world[i], Vec3(0., b.length * 0.5, 0.))
            };
            let span = match name {
                n if n.starts_with("head") => 1.8 * b.length,
                "jaw" => 0.18,
                "ribs" => 0.22,
                "wing" => 1.5,
                "wrist" => 0.9,
                "tail" => {
                    if rig.id == "snake" {
                        0.35
                    } else if rig.patagium {
                        2.7
                    } else {
                        0.75
                    }
                }
                "foot" if rig.patagium => 0.95,
                "foot" | "paw" => b.length * 3.,
                "pelvis" => b.length * 2.7,
                "hock" => b.radius * 15.,
                _ => b.length * 1.7,
            };
            view.scale = size as f32 / span;
            view.offset = Vec3::default();
            let p = view.project(center);
            view.offset = Vec3(size as f32 * 0.5 - p.0, size as f32 * 0.5 - p.1, 0.);
        }
        if rig.patagium && focus == "skull" {
            if name == "head-side" {
                rasterize(rig, &tris, split, &view, Layer::Muscles, None, [size; 2])
                    .image
                    .save(output.join(format!("{}-head-muscles.png", rig.id)))
                    .unwrap();
            }
            let skull: Vec<_> = tris[..split]
                .iter()
                .filter(|t| {
                    matches!(
                        rig.bones[t.bone].id.split('.').next().unwrap(),
                        "skull" | "jaw" | "horn" | "fang"
                    )
                })
                .cloned()
                .collect();
            let (yaw, pitch) = if name == "head" {
                (45., 18.)
            } else {
                (yaw, pitch)
            };
            let cam = Camera {
                yaw,
                pitch,
                zoom: 1.,
            };
            let view = View::fit(skull.iter().flat_map(|t| t.p.iter()), cam, [size; 2]);
            rasterize(
                rig,
                &skull,
                skull.len(),
                &view,
                Layer::Skeleton,
                None,
                [size; 2],
            )
            .image
            .save(output.join(format!(
                "{}-skull-{}.png",
                rig.id,
                name.strip_prefix("head-").unwrap_or("oblique")
            )))
            .unwrap();
        }
        let mut pair = image::RgbaImage::new(size * 2, size);
        for (j, layer) in [Layer::Skeleton, Layer::Both].into_iter().enumerate() {
            let frame = rasterize(rig, &tris, split, &view, layer, None, [size; 2]);
            image::imageops::replace(&mut pair, &frame.image, (j as u32 * size).into(), 0);
        }
        pair.save(output.join(format!("{}-{name}.png", rig.id)))
            .unwrap();
    }
}
