//! Поиск референсов по 3D-черепу.
//!
//! Данные фотографий и модели черепов взяты из открытого проекта x6ud
//! `search-photos-by-model-tool` (MIT, см. assets/skull-search/LICENSE-x6ud-MIT.txt):
//! у каждой фотографии заранее размечен ракурс головы (rx, ry, rz) и квадрат кропа
//! (cx, cy, cs). Поиск сравнивает ориентацию черепа с ракурсом фото по кватернионам,
//! как в оригинале, и показывает 30 самых близких фото.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct PhotoRecord {
    pub rx: f32,
    pub ry: f32,
    pub rz: f32,
    pub url: String,
    #[serde(default)]
    pub cx: f32,
    #[serde(default)]
    pub cy: f32,
    #[serde(default)]
    pub cs: f32,
    #[serde(default)]
    pub w: f32,
    #[serde(default)]
    pub h: f32,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub au: Option<String>,
    #[serde(default)]
    pub src: Option<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct SkullModel {
    pub name: String,
    pub file: String,
    #[serde(default)]
    pub origin: String,
}

pub fn load_photos() -> Vec<PhotoRecord> {
    serde_json::from_str(include_str!("../assets/skull-search/photos.json")).unwrap_or_default()
}

pub fn load_models() -> Vec<SkullModel> {
    serde_json::from_str(include_str!("../assets/skull-search/models.json")).unwrap_or_default()
}

/// Уникальные теги видов в алфавитном порядке.
pub fn species_tags(photos: &[PhotoRecord]) -> Vec<String> {
    let mut tags: Vec<String> = photos.iter().flat_map(|p| p.tags.iter().cloned()).collect();
    tags.sort();
    tags.dedup();
    tags
}

/// Номер фото Flickr из имени файла вида `.../5214616718_006315cba7_b.jpg`.
pub fn flickr_id(url: &str) -> Option<String> {
    let name = url.rsplit('/').next()?;
    let id = name.split('_').next()?;
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
}

#[derive(Clone, Copy, Debug)]
struct Q {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

fn quaternion(yaw: f32, pitch: f32, roll: f32) -> Q {
    let cy = (yaw * 0.5).cos();
    let sy = (yaw * 0.5).sin();
    let cp = (pitch * 0.5).cos();
    let sp = (pitch * 0.5).sin();
    let cr = (roll * 0.5).cos();
    let sr = (roll * 0.5).sin();
    Q {
        x: cy * cp * cr + sy * sp * sr,
        y: cy * cp * sr - sy * sp * cr,
        z: sy * cp * sr + cy * sp * cr,
        w: sy * cp * cr - cy * sp * sr,
    }
}

fn deg_euler_to_quaternion(x: f32, y: f32, z: f32) -> Q {
    let d = std::f32::consts::PI / 180.0;
    quaternion(z * d, y * d, x * d)
}

fn distance(a: Q, b: Q) -> f32 {
    let prod = a.x * b.x + a.y * b.y + a.z * b.z + a.w * b.w;
    1.0 - prod * prod
}

#[derive(Clone, Debug, PartialEq)]
pub struct SkullMatch {
    pub index: usize,
    pub flip: bool,
    pub distance: f32,
}

/// Поиск 30 ближайших по ракурсу фото (логика x6ud: сравнение кватернионов и
/// зеркальный вариант, если знаки поворота по Y у модели и фото разные).
pub fn search(
    photos: &[PhotoRecord],
    species: Option<&str>,
    rotation: [f32; 3],
) -> Vec<SkullMatch> {
    let direction = deg_euler_to_quaternion(
        rotation[0] + 180.0,
        rotation[1] + 180.0,
        rotation[2] + 180.0,
    );
    let mut result: Vec<SkullMatch> = photos
        .iter()
        .enumerate()
        .filter(|(_, item)| species.is_none_or(|tag| item.tags.iter().any(|t| t == tag)))
        .map(|(index, item)| {
            let flip = item.ry * rotation[1] < 0.0;
            let ry = if flip { -item.ry } else { item.ry };
            let rz = if flip { -item.rz } else { item.rz };
            let photo_q = deg_euler_to_quaternion(item.rx + 180.0, ry + 180.0, rz + 180.0);
            SkullMatch {
                index,
                flip,
                distance: distance(direction, photo_q),
            }
        })
        .collect();
    result.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    result.truncate(30);
    result
}

/// Находит папку с OBJ-моделями черепов рядом с программой или в проекте.
pub fn models_dir() -> Option<std::path::PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets").join("skull-search").join("models"));
            if let Some(root) = dir.parent().and_then(|p| p.parent()) {
                candidates.push(root.join("assets").join("skull-search").join("models"));
            }
        }
    }
    candidates.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("skull-search")
            .join("models"),
    );
    candidates.into_iter().find(|dir| dir.is_dir())
}

#[derive(Clone, Copy, Debug)]
struct V(f32, f32, f32);

impl V {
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
    fn norm(self) -> Self {
        let l = self.dot(self).sqrt();
        if l < 1e-9 {
            Self(0.0, 1.0, 0.0)
        } else {
            self.mul(1.0 / l)
        }
    }
}

type M3 = [[f32; 3]; 3];
fn rot_x(a: f32) -> M3 {
    let (s, c) = a.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}
fn rot_y(a: f32) -> M3 {
    let (s, c) = a.to_radians().sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}
fn rot_z(a: f32) -> M3 {
    let (s, c) = a.to_radians().sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}
fn mul3(a: M3, b: M3) -> M3 {
    let mut out = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}
fn apply(m: M3, v: V) -> V {
    V(
        m[0][0] * v.0 + m[0][1] * v.1 + m[0][2] * v.2,
        m[1][0] * v.0 + m[1][1] * v.1 + m[1][2] * v.2,
        m[2][0] * v.0 + m[2][1] * v.1 + m[2][2] * v.2,
    )
}

/// Нормализованная модель: вершины центрированы и вписаны в куб [-1, 1],
/// грани хранятся индексами (чтобы не считать поворот и проекцию по три раза на грань).
#[derive(Clone, Debug)]
pub struct SkullMesh {
    vertices: Vec<V>,
    normals: Vec<V>,
    faces: Vec<[usize; 3]>,
    /// Можно ли отсекать обратные грани (у модели согласованы нормали).
    cull: bool,
}

impl SkullMesh {
    pub(crate) fn into_geometry(self) -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
        (
            self.vertices
                .into_iter()
                .map(|V(x, y, z)| [x, y, z])
                .collect(),
            self.faces,
        )
    }
}

pub fn parse_obj(text: &str) -> Result<SkullMesh> {
    let mut raw: Vec<V> = Vec::new();
    let mut faces: Vec<[usize; 3]> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let mut it = rest.split_whitespace();
            let x: f32 = it.next().context("нет x")?.parse()?;
            let y: f32 = it.next().context("нет y")?.parse()?;
            let z: f32 = it.next().context("нет z")?.parse()?;
            raw.push(V(x, y, z));
        } else if let Some(rest) = line.strip_prefix("f ") {
            let idx: Vec<usize> = rest
                .split_whitespace()
                .filter_map(|part| part.split('/').next()?.parse::<usize>().ok())
                .filter_map(|i| i.checked_sub(1))
                .collect();
            for k in 1..idx.len().saturating_sub(1) {
                faces.push([idx[0], idx[k], idx[k + 1]]);
            }
        }
    }
    anyhow::ensure!(!raw.is_empty() && !faces.is_empty(), "в OBJ нет граней");
    let mut min = V(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut max = V(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for v in &raw {
        min = V(min.0.min(v.0), min.1.min(v.1), min.2.min(v.2));
        max = V(max.0.max(v.0), max.1.max(v.1), max.2.max(v.2));
    }
    let center = min.add(max).mul(0.5);
    let max_dim = (max.0 - min.0)
        .max(max.1 - min.1)
        .max(max.2 - min.2)
        .max(0.0001);
    let scale = 2.0 / max_dim;
    let vertices: Vec<V> = raw.iter().map(|v| v.sub(center).mul(scale)).collect();
    let mut faces_keep = Vec::with_capacity(faces.len());
    let mut face_normals = Vec::with_capacity(faces.len());
    for [a, b, c] in faces {
        let (Some(&va), Some(&vb), Some(&vc)) = (vertices.get(a), vertices.get(b), vertices.get(c))
        else {
            continue;
        };
        let n = vb.sub(va).cross(vc.sub(va)).norm();
        faces_keep.push([a, b, c]);
        face_normals.push(n);
    }
    anyhow::ensure!(!faces_keep.is_empty(), "в OBJ нет корректных граней");
    // Согласованность нормалей: наружу или внутрь смотрит большинство граней.
    let mut outward = 0i32;
    let mut inward = 0i32;
    for ([a, b, c], n) in faces_keep.iter().zip(face_normals.iter()) {
        let centroid = vertices[*a]
            .add(vertices[*b])
            .add(vertices[*c])
            .mul(1.0 / 3.0);
        if n.dot(centroid) >= 0.0 {
            outward += 1;
        } else {
            inward += 1;
        }
    }
    let total = (outward + inward).max(1) as f32;
    let sign = if inward as f32 / total >= 0.8 && outward < inward {
        -1.0
    } else {
        1.0
    };
    let _ = outward;
    let normals: Vec<V> = face_normals.iter().map(|n| n.mul(sign)).collect();
    Ok(SkullMesh {
        vertices,
        normals,
        faces: faces_keep,
        cull: false,
    })
}

pub fn load_obj(path: &Path) -> Result<SkullMesh> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Не удалось прочитать {}", path.display()))?;
    parse_obj(&text)
}

/// Рендер черепа в фиксированную камеру спереди. Поворот модели — эйлер XYZ
/// (как `Object3D.rotation` в Three.js/x6ud), `zoom` — приближение.
pub fn render_skull(
    mesh: &SkullMesh,
    rotation: [f32; 3],
    zoom: f32,
    size: u32,
) -> image::RgbaImage {
    let size = size.clamp(128, 1024);
    let half = size as f32 * 0.5;
    // Three.js Euler order 'XYZ': R = Rx * Ry * Rz.
    let rot = mul3(
        rot_x(rotation[0]),
        mul3(rot_y(rotation[1]), rot_z(rotation[2])),
    );
    let dist = 2.9 / zoom.clamp(0.5, 1.5);
    let f = 1.0 / (45f32.to_radians() * 0.5).tan();
    let mut color = vec![[24.0f32, 26.0, 31.0]; (size * size) as usize];
    let mut depth = vec![f32::INFINITY; (size * size) as usize];
    let light = V(0.35, 0.65, 0.67).norm();
    let fill = V(-0.5, 0.25, 0.83).norm();

    let mut screen: Vec<Option<(f32, f32, f32)>> = Vec::with_capacity(mesh.vertices.len());
    let mut world: Vec<V> = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let p = apply(rot, *v);
        world.push(p);
        let z = dist - p.2;
        if z <= 0.05 {
            screen.push(None);
        } else {
            screen.push(Some((
                half + p.0 * f / z * half,
                half - p.1 * f / z * half,
                z,
            )));
        }
    }
    let view = V(0.0, 0.0, dist);
    for (face, normal) in mesh.faces.iter().zip(mesh.normals.iter()) {
        let (Some(p0), Some(p1), Some(p2)) = (screen[face[0]], screen[face[1]], screen[face[2]])
        else {
            continue;
        };
        let (sx0, sy0, z0) = p0;
        let (sx1, sy1, z1) = p1;
        let (sx2, sy2, z2) = p2;
        let area = (sx1 - sx0) * (sy2 - sy0) - (sx2 - sx0) * (sy1 - sy0);
        if area.abs() < 0.02 {
            continue;
        }
        let rn = apply(rot, *normal);
        let centroid = world[face[0]]
            .add(world[face[1]])
            .add(world[face[2]])
            .mul(1.0 / 3.0);
        let view_dir = view.sub(centroid);
        let facing = rn.dot(view_dir);
        if mesh.cull && facing <= 0.0 {
            continue;
        }
        let rn = if facing >= 0.0 { rn } else { rn.mul(-1.0) };
        let shade = (0.26 + 0.64 * rn.dot(light).max(0.0) + 0.18 * rn.dot(fill).max(0.0)).min(1.1);
        let min_x = sx0.min(sx1).min(sx2).floor().max(0.0) as i32;
        let max_x = sx0.max(sx1).max(sx2).ceil().min(size as f32 - 1.0) as i32;
        let min_y = sy0.min(sy1).min(sy2).floor().max(0.0) as i32;
        let max_y = sy0.max(sy1).max(sy2).ceil().min(size as f32 - 1.0) as i32;
        if min_x > max_x || min_y > max_y {
            continue;
        }
        let inv = 1.0 / area;
        let c = [0.86 * shade, 0.82 * shade, 0.73 * shade];
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((sx1 - px) * (sy2 - py) - (sx2 - px) * (sy1 - py)) * inv;
                let w1 = ((sx2 - px) * (sy0 - py) - (sx0 - px) * (sy2 - py)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < -0.001 || w1 < -0.001 || w2 < -0.001 {
                    continue;
                }
                let z = 1.0 / (w0 / z0 + w1 / z1 + w2 / z2);
                let idx = (y * size as i32 + x) as usize;
                if z >= depth[idx] {
                    continue;
                }
                depth[idx] = z;
                color[idx] = [c[0] * 255.0, c[1] * 255.0, c[2] * 255.0];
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
    image::RgbaImage::from_raw(size, size, out).expect("буфер совпадает с размером")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(rx: f32, ry: f32, rz: f32, tags: &[&str]) -> PhotoRecord {
        PhotoRecord {
            rx,
            ry,
            rz,
            url: "https://farm1.static.flickr.com/1/12345_abc_b.jpg".into(),
            cx: 0.0,
            cy: 0.0,
            cs: 100.0,
            w: 1024.0,
            h: 1024.0,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            au: None,
            src: None,
        }
    }

    #[test]
    fn quaternion_distance_prefers_same_orientation() {
        let photos = vec![
            rec(0.0, 0.0, 0.0, &["horse"]),
            rec(90.0, 0.0, 0.0, &["horse"]),
            rec(0.0, 90.0, 0.0, &["dog"]),
        ];
        let hits = search(&photos, Some("horse"), [0.0, 0.0, 0.0]);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].index, 0);
        assert!(hits[0].distance <= hits[1].distance);
        let hits = search(&photos, None, [0.0, 90.0, 0.0]);
        assert_eq!(hits[0].index, 2);
        assert!(!hits[0].flip);
        let hits = search(&photos, None, [0.0, -90.0, 0.0]);
        assert!(hits[0].flip);
    }

    #[test]
    fn flickr_id_and_tags_are_extracted() {
        assert_eq!(
            flickr_id("https://farm6.static.flickr.com/5245/5214616718_006315cba7_b.jpg"),
            Some("5214616718".into())
        );
        assert_eq!(flickr_id("https://example.org/a.jpg"), None);
        let tags = species_tags(&[
            rec(0.0, 0.0, 0.0, &["horse", "fox"]),
            rec(0.0, 0.0, 0.0, &["horse"]),
        ]);
        assert_eq!(tags, vec!["fox".to_string(), "horse".to_string()]);
    }

    #[test]
    fn obj_parses_and_renders_a_triangle() {
        let obj = "v -1 -1 0\nv 1 -1 0\nv 0 1 0\nf 1 2 3\n";
        let mesh = parse_obj(obj).unwrap();
        assert_eq!(mesh.faces.len(), 1);
        let img = render_skull(&mesh, [0.0, 0.0, 0.0], 1.0, 128);
        assert_eq!(img.dimensions(), (128, 128));
        let lit = img
            .pixels()
            .filter(|p| p[0] > 70 || p[1] > 70 || p[2] > 70)
            .count();
        assert!(lit > 50, "треугольник должен быть виден");
        assert!(parse_obj("v 0 0 0\n").is_err());
    }
}
