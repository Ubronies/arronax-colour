//! 3D-анатомия: иерархия костей, позы, клипы и программный рендер скелета.
//!
//! Рендер не зависит от GUI: на вход подаются JSON-риг и кадр камеры/позы, на выходе —
//! RGBA-картинка. Это позволяет проверять движок headless-тестами, а готовые GLB/риги
//! подключать позже через тот же контракт `assets/anatomy/<вид>/meta.json`.

use serde::Deserialize;
use std::path::Path;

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
    #[serde(default)]
    pub offset: [f32; 3],
    #[serde(default = "default_radii")]
    pub radii: [f32; 3],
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
}

impl Pose {
    pub fn for_rig(rig: &Rig) -> Self {
        Self {
            rotations: vec![[0.0; 3]; rig.bones.len()],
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
            yaw: 35.0,
            pitch: 14.0,
            zoom: 1.0,
        }
    }
}

impl Rig {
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
        let duration = anim.duration.max(0.001);
        let t = if anim.r#loop {
            time.rem_euclid(duration)
        } else {
            time.clamp(0.0, duration)
        };
        for track in &anim.tracks {
            let Some(bone) = self.bone_index(&track.bone) else {
                continue;
            };
            let Some(rot) = sample_frames(&track.frames, t) else {
                continue;
            };
            pose.rotations[bone] = rot;
        }
        pose
    }
}

fn sample_frames(frames: &[[f32; 4]], t: f32) -> Option<[f32; 3]> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 {
        return Some(frames[0][1..4].try_into().unwrap());
    }
    let mut prev = frames[0];
    for &next in &frames[1..] {
        if t <= next[0] {
            let span = (next[0] - prev[0]).max(0.0001);
            let k = ((t - prev[0]) / span).clamp(0.0, 1.0);
            let mut out = [0.0; 3];
            for i in 0..3 {
                out[i] = prev[i + 1] + (next[i + 1] - prev[i + 1]) * k;
            }
            return Some(out);
        }
        prev = next;
    }
    Some(frames[frames.len() - 1][1..4].try_into().unwrap())
}

#[derive(Clone, Copy, Debug)]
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
        p: Vec3(0.0, 0.0, 0.0),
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

struct Tri {
    p: [Vec3; 3],
    n: [Vec3; 3],
    c: [f32; 3],
    alpha: f32,
}

#[allow(clippy::too_many_arguments)]
fn push_sphere(
    tris: &mut Vec<Tri>,
    center: Vec3,
    radii: Vec3,
    basis: [[f32; 3]; 3],
    color: [f32; 3],
    alpha: f32,
    rings: usize,
    sectors: usize,
) {
    let point = |lat: f32, lon: f32| -> (Vec3, Vec3) {
        let (sl, cl) = lat.sin_cos();
        let (so, co) = lon.sin_cos();
        let unit = Vec3(cl * co, sl, cl * so);
        let local = Vec3(unit.0 * radii.0, unit.1 * radii.1, unit.2 * radii.2);
        let normal = Vec3(unit.0 / radii.0, unit.1 / radii.1, unit.2 / radii.2).norm();
        (
            center.add(mat_vec(basis, local)),
            mat_vec(basis, normal).norm(),
        )
    };
    for r in 0..rings {
        let lat0 = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * r as f32 / rings as f32;
        let lat1 =
            -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (r + 1) as f32 / rings as f32;
        for s in 0..sectors {
            let lon0 = std::f32::consts::TAU * s as f32 / sectors as f32;
            let lon1 = std::f32::consts::TAU * (s + 1) as f32 / sectors as f32;
            let (p00, n00) = point(lat0, lon0);
            let (p01, n01) = point(lat0, lon1);
            let (p10, n10) = point(lat1, lon0);
            let (p11, n11) = point(lat1, lon1);
            for (p, n) in [
                ([p00, p10, p11], [n00, n10, n11]),
                ([p00, p11, p01], [n00, n11, n01]),
            ] {
                tris.push(Tri {
                    p,
                    n,
                    c: color,
                    alpha,
                });
            }
        }
    }
}

fn push_cylinder(
    tris: &mut Vec<Tri>,
    xf: Xf,
    length: f32,
    radius: f32,
    color: [f32; 3],
    alpha: f32,
    sectors: usize,
) {
    if length <= 0.0001 {
        return;
    }
    let a = xf.p;
    let b = xf_point(xf, Vec3(0.0, length, 0.0));
    let axis = b.sub(a).norm();
    let ref_up = if axis.1.abs() > 0.9 {
        Vec3(1.0, 0.0, 0.0)
    } else {
        Vec3(0.0, 1.0, 0.0)
    };
    let u = axis.cross(ref_up).norm();
    let v = axis.cross(u).norm();
    for s in 0..sectors {
        let a0 = std::f32::consts::TAU * s as f32 / sectors as f32;
        let a1 = std::f32::consts::TAU * (s + 1) as f32 / sectors as f32;
        let dir0 = u.mul(a0.cos()).add(v.mul(a0.sin())).norm();
        let dir1 = u.mul(a1.cos()).add(v.mul(a1.sin())).norm();
        let p0 = a.add(dir0.mul(radius));
        let p1 = a.add(dir1.mul(radius));
        let p2 = b.add(dir0.mul(radius * 0.82));
        let p3 = b.add(dir1.mul(radius * 0.82));
        tris.push(Tri {
            p: [p0, p2, p3],
            n: [dir0, dir0, dir1],
            c: color,
            alpha,
        });
        tris.push(Tri {
            p: [p0, p3, p1],
            n: [dir0, dir1, dir1],
            c: color,
            alpha,
        });
    }
}

fn build_mesh(rig: &Rig, pose: &Pose, layer: Layer, selected: Option<usize>) -> Vec<Tri> {
    let mut tris = Vec::new();
    let world = world_transforms(rig, pose);
    let bone_color = [0.87, 0.83, 0.73];
    let joint_color = [0.96, 0.72, 0.36];
    let selected_color = [0.67, 0.96, 0.85];
    let muscle_color = [0.74, 0.27, 0.23];
    if matches!(layer, Layer::Skeleton | Layer::Both) {
        for (i, bone) in rig.bones.iter().enumerate() {
            let xf = world[i];
            let color = if selected == Some(i) {
                selected_color
            } else {
                bone_color
            };
            push_cylinder(
                &mut tris,
                xf,
                bone.length,
                bone.radius.max(0.005),
                color,
                1.0,
                10,
            );
            let r = bone.radius.max(0.005) * 1.18;
            push_sphere(
                &mut tris,
                xf.p,
                Vec3(r, r, r),
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                if selected == Some(i) || bone.length < 0.05 {
                    color
                } else {
                    joint_color
                },
                1.0,
                5,
                8,
            );
            if bone.length > 0.001 {
                let tip = xf_point(xf, Vec3(0.0, bone.length, 0.0));
                let r = bone.radius.max(0.005) * 0.95;
                push_sphere(
                    &mut tris,
                    tip,
                    Vec3(r, r, r),
                    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                    color,
                    1.0,
                    5,
                    8,
                );
            }
        }
    }
    if matches!(layer, Layer::Muscles | Layer::Both) {
        let alpha = if layer == Layer::Both { 0.72 } else { 1.0 };
        for muscle in &rig.muscles {
            let Some(i) = rig.bone_index(&muscle.bone) else {
                continue;
            };
            let local_r = euler(muscle.rest);
            let xf = xf_mul(
                world[i],
                local_r,
                Vec3(muscle.offset[0], muscle.offset[1], muscle.offset[2]),
            );
            let radii = Vec3(
                muscle.radii[0].abs().max(0.005),
                muscle.radii[1].abs().max(0.005),
                muscle.radii[2].abs().max(0.005),
            );
            push_sphere(&mut tris, xf.p, radii, xf.r, muscle_color, alpha, 7, 10);
        }
    }
    tris
}

fn rig_bounds(rig: &Rig, pose: &Pose) -> (Vec3, f32) {
    let world = world_transforms(rig, pose);
    let mut min = Vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = Vec3(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut add = |p: Vec3| {
        min = Vec3(min.0.min(p.0), min.1.min(p.1), min.2.min(p.2));
        max = Vec3(max.0.max(p.0), max.1.max(p.1), max.2.max(p.2));
    };
    for (i, bone) in rig.bones.iter().enumerate() {
        let xf = world[i];
        add(xf.p);
        add(xf_point(xf, Vec3(0.0, bone.length, 0.0)));
    }
    for muscle in &rig.muscles {
        if let Some(i) = rig.bone_index(&muscle.bone) {
            let xf = xf_mul(
                world[i],
                euler(muscle.rest),
                Vec3(muscle.offset[0], muscle.offset[1], muscle.offset[2]),
            );
            let r = muscle.radii[0].max(muscle.radii[1]).max(muscle.radii[2]);
            add(xf.p.sub(Vec3(r, r, r)));
            add(xf.p.add(Vec3(r, r, r)));
        }
    }
    if !min.0.is_finite() {
        return (Vec3(0.0, 0.5, 0.0), 1.0);
    }
    let center = min.add(max).mul(0.5);
    let size = max.sub(min);
    let radius = size.len() * 0.5;
    (center, radius.max(0.25))
}

struct View {
    eye: Vec3,
    right: Vec3,
    up: Vec3,
    forward: Vec3,
    f: f32,
    half: f32,
}

impl View {
    fn new(rig: &Rig, pose: &Pose, camera: Camera, size: u32) -> Self {
        let (center, radius) = rig_bounds(rig, pose);
        let distance = radius * 2.7 / camera.zoom.clamp(0.35, 3.0);
        let yaw = camera.yaw.to_radians();
        let pitch = camera.pitch.to_radians();
        let eye = center.add(Vec3(
            yaw.sin() * pitch.cos() * distance,
            pitch.sin() * distance,
            yaw.cos() * pitch.cos() * distance,
        ));
        let forward = center.sub(eye).norm();
        let right = forward.cross(Vec3(0.0, 1.0, 0.0)).norm();
        let up = right.cross(forward).norm();
        let fov = 42f32.to_radians();
        let f = 1.0 / (fov * 0.5).tan();
        Self {
            eye,
            right,
            up,
            forward,
            f,
            half: size as f32 * 0.5,
        }
    }

    fn project(&self, p: Vec3) -> Option<(f32, f32, f32)> {
        let v = p.sub(self.eye);
        let x = v.dot(self.right);
        let y = v.dot(self.up);
        let z = v.dot(self.forward);
        if z <= 0.05 {
            return None;
        }
        Some((
            self.half + x * self.f / z * self.half,
            self.half - y * self.f / z * self.half,
            z,
        ))
    }
}

/// Выбор кости кликом: `(nx, ny)` — координаты внутри квадратного кадра (0..1).
pub fn pick_bone(rig: &Rig, pose: &Pose, camera: Camera, nx: f32, ny: f32) -> Option<usize> {
    if rig.bones.is_empty() {
        return None;
    }
    let size = 620u32;
    let view = View::new(rig, pose, camera, size);
    let px = nx.clamp(0.0, 1.0) * size as f32;
    let py = ny.clamp(0.0, 1.0) * size as f32;
    let world = world_transforms(rig, pose);
    let mut best: Option<(f32, usize)> = None;
    // Мышцы перекрывают кость: клик по мышце выбирает её кость.
    for muscle in &rig.muscles {
        let Some(i) = rig.bone_index(&muscle.bone) else {
            continue;
        };
        let xf = xf_mul(
            world[i],
            euler(muscle.rest),
            Vec3(muscle.offset[0], muscle.offset[1], muscle.offset[2]),
        );
        let Some((cx, cy, z)) = view.project(xf.p) else {
            continue;
        };
        let radius = muscle
            .radii
            .iter()
            .copied()
            .fold(0.0f32, f32::max)
            .max(0.01);
        let screen_r = (radius * view.f / z * 0.5 * size as f32).max(6.0);
        let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        if dist <= screen_r + 4.0 {
            let score = dist - screen_r * 0.5 + z * 0.05;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, i));
            }
        }
    }
    for (i, bone) in rig.bones.iter().enumerate() {
        let a = world[i].p;
        let b = xf_point(world[i], Vec3(0.0, bone.length, 0.0));
        let (Some((ax, ay, az)), Some((bx, by, bz))) = (view.project(a), view.project(b)) else {
            continue;
        };
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        let k = if len2 < 1e-4 {
            0.0
        } else {
            (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
        };
        let cx = ax + dx * k;
        let cy = ay + dy * k;
        let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
        let joint_r = (bone.radius.max(0.02) * view.f / (az + bz) * 0.5 * size as f32).max(8.0);
        if dist <= joint_r + 6.0 {
            let z = az + (bz - az) * k;
            let score = dist + z * 0.05;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, i));
            }
        }
    }
    best.map(|(_, i)| i)
}

/// Программный рендер кадра. Размер квадратный, `size × size`.
pub fn render(
    rig: &Rig,
    pose: &Pose,
    camera: Camera,
    layer: Layer,
    selected: Option<usize>,
    size: u32,
) -> image::RgbaImage {
    let size = size.clamp(128, 1024);
    let view = View::new(rig, pose, camera, size);
    let eye = view.eye;
    let right = view.right;
    let up = view.up;
    let forward = view.forward;
    let f = view.f;
    let half = view.half;

    let mut color = vec![[24.0f32, 26.0, 31.0]; (size * size) as usize];
    let mut depth = vec![f32::INFINITY; (size * size) as usize];

    let project = |p: Vec3| -> Option<(f32, f32, f32)> {
        let v = p.sub(eye);
        let x = v.dot(right);
        let y = v.dot(up);
        let z = v.dot(forward);
        if z <= 0.05 {
            return None;
        }
        let nx = x * f / z;
        let ny = y * f / z;
        Some((half + nx * half, half - ny * half, z))
    };

    let light_dir = Vec3(0.35, 0.8, 0.5).norm();
    let fill_dir = Vec3(-0.6, 0.2, -0.5).norm();
    let tris = build_mesh(rig, pose, layer, selected);
    for tri in &tris {
        if tri.alpha >= 0.999 {
            let centroid = tri.p[0].add(tri.p[1]).add(tri.p[2]).mul(1.0 / 3.0);
            let normal = tri.n[0].add(tri.n[1]).add(tri.n[2]);
            if normal.dot(eye.sub(centroid)) <= 0.0 {
                continue;
            }
        }
        let Some((sx0, sy0, z0)) = project(tri.p[0]) else {
            continue;
        };
        let Some((sx1, sy1, z1)) = project(tri.p[1]) else {
            continue;
        };
        let Some((sx2, sy2, z2)) = project(tri.p[2]) else {
            continue;
        };
        let area = (sx1 - sx0) * (sy2 - sy0) - (sx2 - sx0) * (sy1 - sy0);
        if area.abs() < 0.01 {
            continue;
        }
        let min_x = sx0.min(sx1).min(sx2).floor().max(0.0) as i32;
        let max_x = sx0.max(sx1).max(sx2).ceil().min(size as f32 - 1.0) as i32;
        let min_y = sy0.min(sy1).min(sy2).floor().max(0.0) as i32;
        let max_y = sy0.max(sy1).max(sy2).ceil().min(size as f32 - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            continue;
        }
        let inv_area = 1.0 / area;
        let shade = |n: Vec3| -> f32 {
            let diff = n.dot(light_dir).max(0.0);
            let fill = n.dot(fill_dir).max(0.0);
            (0.30 + 0.62 * diff + 0.16 * fill).min(1.15)
        };
        let s0 = shade(tri.n[0]);
        let s1 = shade(tri.n[1]);
        let s2 = shade(tri.n[2]);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((sx1 - px) * (sy2 - py) - (sx2 - px) * (sy1 - py)) * inv_area;
                let w1 = ((sx2 - px) * (sy0 - py) - (sx0 - px) * (sy2 - py)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                    continue;
                }
                let z = 1.0 / (w0 / z0 + w1 / z1 + w2 / z2);
                let idx = (y * size as i32 + x) as usize;
                if tri.alpha >= 0.999 {
                    if z >= depth[idx] {
                        continue;
                    }
                    depth[idx] = z;
                } else if z >= depth[idx] {
                    continue;
                }
                let sh = w0 * s0 + w1 * s1 + w2 * s2;
                let src = [
                    (tri.c[0] * sh * 255.0).clamp(0.0, 255.0),
                    (tri.c[1] * sh * 255.0).clamp(0.0, 255.0),
                    (tri.c[2] * sh * 255.0).clamp(0.0, 255.0),
                ];
                let dst = color[idx];
                if tri.alpha >= 0.999 {
                    color[idx] = src;
                } else {
                    let a = tri.alpha;
                    color[idx] = [
                        dst[0] * (1.0 - a) + src[0] * a,
                        dst[1] * (1.0 - a) + src[1] * a,
                        dst[2] * (1.0 - a) + src[2] * a,
                    ];
                }
            }
        }
    }
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for c in color {
        out.extend_from_slice(&[
            c[0].clamp(0.0, 255.0) as u8,
            c[1].clamp(0.0, 255.0) as u8,
            c[2].clamp(0.0, 255.0) as u8,
            255,
        ]);
    }
    image::RgbaImage::from_raw(size, size, out).expect("размер буфера совпадает")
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
            Ok(rig) => rigs.push(rig),
            Err(e) => eprintln!("anatomy: {}: {e}", path.display()),
        }
    }
    rigs.sort_by(|a, b| a.name.cmp(&b.name));
    rigs
}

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
        let skeleton = render(&rig, &pose, Camera::default(), Layer::Skeleton, None, 200);
        let muscles = render(&rig, &pose, Camera::default(), Layer::Muscles, None, 200);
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
            200,
        );
        let accent = |img: &image::RgbaImage| {
            img.pixels()
                .filter(|p| p[1] > p[0] + 20 && p[1] > 140)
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
                for track in &clip.tracks {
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
                let img = render(&rig, &pose, Camera::default(), layer, None, 160);
                assert!(
                    img.pixels().filter(|p| p[0] > 80).count() > 50,
                    "{}",
                    rig.id
                );
            }
        }
    }

    #[test]
    fn picking_finds_bones_under_cursor() {
        let rig = demo();
        let pose = Pose::for_rig(&rig);
        let mut picked = std::collections::HashSet::new();
        for y in 0..24 {
            for x in 0..24 {
                if let Some(index) = pick_bone(
                    &rig,
                    &pose,
                    Camera::default(),
                    (x as f32 + 0.5) / 24.0,
                    (y as f32 + 0.5) / 24.0,
                ) {
                    picked.insert(index);
                }
            }
        }
        assert!(picked.contains(&rig.bone_index("spine").unwrap()));
        assert!(picked.len() >= 2);
        assert_eq!(
            pick_bone(&rig, &pose, Camera::default(), 0.001, 0.001),
            None
        );
    }
}
