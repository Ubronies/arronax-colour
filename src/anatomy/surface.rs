//! Поверхности в локальных координатах костей. Ось Y идёт от сустава к суставу.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Shape {
    #[default]
    Long,
    Short,
    Humerus,
    Femur,
    Tibia,
    Patella,
    Sternum,
    Ischium,
    FreeRib,
    Vertebra,
    Caudal,
    Blade,
    Ilium,
    Sacrum,
    Rib,
    Cartilage,
    Spine,
    Claw,
    Hoof,
    Toe,
    Keel,
    Head,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub(super) struct Head {
    model: String,
    center: [f32; 3],
    scale: [f32; 3],
    tilt: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct HeadMesh {
    vertices: Vec<(usize, Vec3)>,
    normals: Vec<Vec3>,
    faces: Vec<[usize; 3]>,
    pub(super) materials: Vec<Material>,
}

impl Head {
    pub(super) fn bind(&self, rig: &Rig, models: &Path) -> anyhow::Result<HeadMesh> {
        let index = |id: &str| {
            rig.bone_index(id)
                .ok_or_else(|| anyhow::anyhow!("нет кости {id}"))
        };
        let skull = index("skull")?;
        type HeadParts = (Vec<[f32; 3]>, Vec<[usize; 3]>, Vec<Material>, Vec<usize>);
        let (points, faces, materials, owners): HeadParts =
            if matches!(self.model.as_str(), "dragon" | "wyvern") {
                let built = build_fantasy_head(&self.model);
                let owners = built
                    .jaw
                    .iter()
                    .map(|&jaw| if jaw { index("jaw") } else { Ok(skull) })
                    .collect::<anyhow::Result<Vec<_>>>()?;
                let points = built.points.into_iter().map(|p| [p.0, p.1, p.2]).collect();
                (points, built.faces, built.materials, owners)
            } else {
                // Области привязки относятся к конкретным OBJ из поставки x6ud.
                let count = match self.model.as_str() {
                    "horse" => 8227,
                    "wolf" => 5821,
                    "python" => 10184,
                    "alligator" => 4809,
                    _ => anyhow::bail!("неизвестная модель черепа"),
                };
                let (points, faces) =
                    crate::skull::load_obj(&models.join(format!("{}-skull.obj", self.model)))?
                        .into_geometry();
                anyhow::ensure!(points.len() == count, "другая версия OBJ");
                let mut owners = vec![skull; count];
                match self.model.as_str() {
                    "horse" => owners[5789..].fill(index("jaw")?),
                    "wolf" => owners[..1807].fill(index("jaw")?),
                    "alligator" => owners[3382..].fill(index("jaw")?),
                    _ => {
                        // У питона вершины двух ветвей нижней челюсти перемешаны.
                        let mut adjacent = vec![Vec::new(); count];
                        for &[a, b, c] in &faces {
                            adjacent[a].push(b);
                            adjacent[b].push(c);
                            adjacent[c].push(a);
                        }
                        // Квадратные кости уже есть в OBJ. Они соединяют
                        // череп с ветвями челюсти и поворачиваются отдельно.
                        for (seed, bone) in [
                            (486, "jaw.L"),
                            (81, "jaw.R"),
                            (2075, "quadrate.L"),
                            (0, "quadrate.R"),
                        ] {
                            let owner = index(bone)?;
                            let mut stack = vec![seed];
                            while let Some(i) = stack.pop() {
                                if owners[i] == skull {
                                    owners[i] = owner;
                                    stack.extend_from_slice(&adjacent[i]);
                                }
                            }
                        }
                    }
                }
                let materials = vec![Material::Solid(IVORY); faces.len()];
                (points, faces, materials, owners)
            };
        let rest = world_transforms(rig, &Pose::default());
        let basis = xf_mul(rest[skull], rot_x(self.tilt - 90.), self.center.into());
        let [w, h, l] = self.scale;
        let count = points.len();
        let vertices: Vec<_> = points
            .into_iter()
            .zip(owners)
            .map(|([x, y, z], i)| {
                let p = xf_point(basis, Vec3(x * w, y * h, z * l));
                (i, rest[i].local(p))
            })
            .collect();
        let mut normals = vec![Vec3::default(); count];
        for &[a, b, c] in &faces {
            let p = vertices[a].1;
            let n = vertices[b].1.sub(p).cross(vertices[c].1.sub(p));
            for i in [a, b, c] {
                normals[i] = normals[i].add(n);
            }
        }
        normals.iter_mut().for_each(|n| *n = n.norm());
        Ok(HeadMesh {
            vertices,
            normals,
            faces,
            materials,
        })
    }
}

pub(super) const TOOTH: [f32; 3] = [0.99, 0.94, 0.82];

struct FantasyHead {
    points: Vec<Vec3>,
    jaw: Vec<bool>,
    faces: Vec<[usize; 3]>,
    materials: Vec<Material>,
}

// Полушаг Catmull–Rom сохраняет заданные сечения в местах крепления.
fn smooth_sections<const N: usize>(rows: &[[f32; N]]) -> Vec<[f32; N]> {
    let mut out = Vec::with_capacity(rows.len() * 2 - 1);
    for (i, pair) in rows.windows(2).enumerate() {
        let a = rows[i.saturating_sub(1)];
        let b = pair[0];
        let c = pair[1];
        let d = rows[(i + 2).min(rows.len() - 1)];
        out.push(b);
        out.push(std::array::from_fn(|j| {
            (b[j] + c[j]) * 0.5 + (b[j] - a[j] + c[j] - d[j]) * 0.0625
        }));
    }
    out.push(rows[rows.len() - 1]);
    out
}

impl FantasyHead {
    fn add_grid(&mut self, rings: &[Vec<Vec3>], color: [f32; 3], jaw: bool) {
        let Some(sides) = rings.first().map(Vec::len) else {
            return;
        };
        let mut prev = 0;
        let mut prev_pole = false;
        for (i, ring) in rings.iter().enumerate() {
            // Один индекс на полюсе даёт общую нормаль всем сходящимся граням.
            let pole = ring[0].sub(ring[sides / 2]).len() < 1e-7;
            let base = self.points.len();
            self.points
                .extend_from_slice(if pole { &ring[..1] } else { ring });
            self.jaw.resize(self.points.len(), jaw);
            if i > 0 {
                for j in 0..sides {
                    let k = (j + 1) % sides;
                    let a = prev + if prev_pole { 0 } else { j };
                    let c = base + if pole { 0 } else { j };
                    if !prev_pole {
                        self.faces.push([a, c, prev + k]);
                    }
                    if !pole {
                        self.faces
                            .push([if prev_pole { prev } else { prev + k }, c, base + k]);
                    }
                }
            }
            prev = base;
            prev_pole = pole;
        }
        self.materials
            .resize(self.faces.len(), Material::Solid(color));
    }

    fn ellipsoid(
        &mut self,
        center: Vec3,
        radii: Vec3,
        nu: usize,
        nv: usize,
        color: [f32; 3],
        jaw: bool,
    ) {
        let mut rings = Vec::with_capacity(nv + 1);
        for v in 0..=nv {
            let lat = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * v as f32 / nv as f32;
            let (sl, cl) = lat.sin_cos();
            let mut ring = Vec::with_capacity(nu);
            for u in 0..nu {
                let lon = std::f32::consts::TAU * u as f32 / nu as f32;
                let (so, co) = lon.sin_cos();
                ring.push(center.add(Vec3(radii.0 * cl * co, radii.1 * sl, radii.2 * cl * so)));
            }
            rings.push(ring);
        }
        self.add_grid(&rings, color, jaw);
    }

    fn loft_z(
        &mut self,
        sections: &[(f32, f32, f32, f32)],
        sides: usize,
        color: [f32; 3],
        jaw: bool,
    ) {
        let rows: Vec<_> = sections.iter().map(|&(z, y, w, h)| [z, y, w, h]).collect();
        let rings: Vec<Vec<Vec3>> = smooth_sections(&rows)
            .into_iter()
            .map(|[z, cy, rx, ry]| {
                (0..sides)
                    .map(|j| {
                        let a = std::f32::consts::TAU * j as f32 / sides as f32;
                        let (s, c) = a.sin_cos();
                        Vec3(rx * c, cy + ry * s, z)
                    })
                    .collect()
            })
            .collect();
        self.add_grid(&rings, color, jaw);
    }

    fn basis_for(axis: Vec3) -> (Vec3, Vec3) {
        let reference = if axis.1.abs() > 0.92 {
            Vec3(1., 0., 0.)
        } else {
            Vec3(0., 1., 0.)
        };
        let u = axis.cross(reference).norm();
        let v = axis.cross(u).norm();
        (u, v)
    }

    fn cone(
        &mut self,
        base: Vec3,
        tip: Vec3,
        radius: f32,
        sides: usize,
        color: [f32; 3],
        jaw: bool,
    ) {
        let axis = tip.sub(base);
        let (u, v) = Self::basis_for(axis.norm());
        let mut rings = Vec::with_capacity(6);
        for step in 0..=5 {
            let t = step as f32 / 5.;
            let c = base
                .add(axis.mul(t))
                .add(Vec3(0., 0., 1.35 * radius * t * (1. - t)));
            let r = radius * (1. - t * t).max(0.).powf(0.82);
            let mut ring = Vec::with_capacity(sides);
            for j in 0..sides {
                let a = std::f32::consts::TAU * j as f32 / sides as f32;
                let (s, co) = a.sin_cos();
                ring.push(c.add(u.mul(co * r)).add(v.mul(s * r)));
            }
            rings.push(ring);
        }
        self.add_grid(&rings, color, jaw);
    }

    fn tube(&mut self, path: &[Vec3], radii: &[f32], sides: usize, color: [f32; 3], jaw: bool) {
        // Сглаживаем изломы и переносим ось сечения вдоль гребня,
        // иначе при крутом изгибе соседние кольца перекручиваются.
        let mut curve = Vec::new();
        for i in 0..path.len() - 1 {
            let a = path[i];
            let b = path[i + 1];
            let tangent = b
                .sub(path[i.saturating_sub(1)])
                .sub(path[(i + 2).min(path.len() - 1)].sub(a));
            curve.push((a, radii[i]));
            curve.push((
                a.add(b).mul(0.5).add(tangent.mul(0.0625)),
                (radii[i] + radii[i + 1]) * 0.5,
            ));
        }
        curve.push((*path.last().unwrap(), *radii.last().unwrap()));
        let mut rings = Vec::new();
        let mut u = Self::basis_for(path[1].sub(path[0]).norm()).0;
        for (i, &(p, r)) in curve.iter().enumerate() {
            let prev = curve[i.saturating_sub(1)].0;
            let next = curve[(i + 1).min(curve.len() - 1)].0;
            let axis = next.sub(prev).norm();
            let v = axis.cross(u).norm();
            u = v.cross(axis).norm();
            let ring = |offset: f32, k: f32| -> Vec<_> {
                (0..sides)
                    .map(|j| {
                        let (s, c) = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
                        p.add(axis.mul(offset * r))
                            .add(u.mul(c * r * k))
                            .add(v.mul(s * r * k))
                    })
                    .collect()
            };
            if i == 0 {
                rings.extend([ring(-0.88, 0.), ring(-0.58, 0.78)]);
            }
            rings.push(ring(0., 1.));
            if i + 1 == curve.len() && r > 0. {
                rings.extend([ring(0.58, 0.78), ring(0.88, 0.)]);
            }
        }
        self.add_grid(&rings, color, jaw);
    }

    // Два контура описывают наружный шов и свободный край кости.
    // Интерполируем по замкнутому контуру, затем заворачиваем край
    // внутрь. Последнее кольцо остаётся открытым.
    fn window(&mut self, outline: [Vec3; 10], lip: [Vec3; 10], recess: Vec3, throat: f32) {
        let center = lip.iter().fold(Vec3::default(), |a, &b| a.add(b)).mul(0.1);
        let sample = |path: &[Vec3; 10], j: usize| {
            let i = j / 4;
            let t = (j % 4) as f32 * 0.25;
            let [a, b, c, d] = [9, 0, 1, 2].map(|k| path[(i + k) % 10]);
            let u = 1. - t;
            b.mul(u * u * (1. + 2. * t))
                .add(c.mul(t * t * (1. + 2. * u)))
                .add(c.sub(a).mul(0.5 * t * u * u))
                .sub(d.sub(b).mul(0.5 * t * t * u))
        };
        let profile = [
            (1., 0.17, 1.),
            (0.82, 0.04, 1.),
            (0.5, 0.01, 1.),
            (0.23, -0.05, 1.),
            (0.08, -0.054, 1.),
            (0., 0., 0.96),
            (0., 0.14, 0.88),
            (0., 0.26, 0.83),
            (0., 0.38, 0.78),
            (0., 0.52, 0.72),
            (0., 0.66, 0.66),
            (0., 0.78, 0.57),
            (0., 0.89, 0.46),
            (0., 0.95, 0.36),
            (0., 1., 0.25),
        ];
        let rings: Vec<Vec<_>> = profile
            .iter()
            .map(|&(edge, depth, _)| {
                (0..40)
                    .map(|j| {
                        let p = sample(&lip, j);
                        let d = f32::max(depth, 0.);
                        // Внутренние стенки неодинаковой толщины, у наружного
                        // края и у канала оставляем исходный контур.
                        let a = std::f32::consts::TAU * j as f32 / 40.;
                        let fold = d * (1. - d) * ((3. * a).cos() * 0.32 + (5. * a).sin() * 0.17);
                        p.add(sample(&outline, j).sub(p).mul(edge))
                            .add(recess.mul(depth))
                            .add(center.sub(p).mul((1. - throat) * (d * d + fold)))
                    })
                    .collect()
            })
            .collect();
        let first = self.points.len();
        let start = self.faces.len();
        self.add_grid(&rings, IVORY, false);
        for (face, material) in self.faces[start..].iter().zip(&mut self.materials[start..]) {
            let shade = face.map(|i| profile[(i - first) / rings[0].len()].2);
            if shade != [1.; 3] {
                *material = Material::Cavity(shade);
            }
        }
    }

    // Продольные сечения парных костей. Высота верхнего и нижнего краёв
    // независима от ширины, наружная стенка уплощена у мест крепления мышц.
    fn plate(&mut self, side: f32, sections: &[[f32; 5]], jaw: bool) {
        let rings: Vec<Vec<_>> = smooth_sections(sections)
            .into_iter()
            .map(|[z, x, lo, hi, w]| {
                (0..16)
                    .map(|i| {
                        let (s, c) = (std::f32::consts::TAU * i as f32 / 16.).sin_cos();
                        let u = (s * (1.22 - 0.22 * s * s) + 1.) * 0.5;
                        Vec3(
                            side * (x + w * (c * (1.18 - 0.18 * c * c) - 0.19 * s)),
                            lo + (hi - lo) * u,
                            z,
                        )
                    })
                    .collect()
            })
            .collect();
        self.add_grid(&rings, IVORY, jaw);
    }
}

fn build_fantasy_head(kind: &str) -> FantasyHead {
    let wyvern = kind == "wyvern";
    let mut h = FantasyHead {
        points: Vec::new(),
        jaw: Vec::new(),
        faces: Vec::new(),
        materials: Vec::new(),
    };
    let (width, reach) = if wyvern { (0.83, 1.08) } else { (1.08, 0.94) };
    // Узкая мозговая капсула между височными ямками, основание черепа,
    // теменная площадка и лобная перемычка. Морда впереди полая.
    let vault = [
        (-0.91, 0.028, 0., 0.),
        (-0.88, 0.042, 0.119, 0.105),
        (-0.83, 0.073, 0.236, 0.17),
        (-0.75, 0.094, 0.303, 0.221),
        (-0.68, 0.101, 0.327, 0.252),
        (-0.57, 0.12, 0.298, 0.276),
        (-0.46, 0.145, 0.237, 0.277),
        (-0.35, 0.163, 0.202, 0.263),
        (-0.26, 0.19, 0.19, 0.218),
        (-0.165, 0.239, 0.142, 0.158),
        (-0.08, 0.306, 0.133, 0.081),
        (0.045, 0.319, 0.174, 0.055),
        (0.135, 0.289, 0.185, 0.053),
        (0.26, 0.237, 0.12, 0.043),
        (0.38, 0.212, 0., 0.),
    ]
    .map(|(z, y, w, r)| (z, y, w * width, r));
    h.loft_z(&vault, 32, IVORY, false);
    h.ellipsoid(
        Vec3(0., -0.048, -0.875),
        Vec3(0.119 * width, 0.095, 0.096),
        24,
        14,
        IVORY,
        false,
    );
    for side in [-1., 1.] {
        let x = side * width;
        let p = |a, b, c| Vec3(x * a, b, c * reach);
        let orbit = if wyvern { 0.228 } else { 0.183 };
        // Задняя стенка, надглазничный край и скуловая дуга переходят
        // в общую орбиту. Зрительный канал направлен назад и к средней линии.
        h.window(
            [
                p(0.39, 0.01, -0.33),
                p(0.396, 0.199, -0.36),
                p(0.331, 0.357, -0.38),
                p(0.174, 0.394, -0.247),
                p(0.118, 0.361, 0.081),
                p(0.172, 0.268, 0.285),
                p(0.275, 0.149, 0.32),
                p(0.312, -0.067, 0.301),
                p(0.397, -0.112, 0.049),
                p(0.431, -0.109, -0.244),
            ],
            [
                p(0.435, 0.041, -orbit * 0.93),
                p(0.422, 0.189, -orbit * 1.12),
                p(0.41, 0.303, -orbit * 0.89),
                p(0.395, 0.327, -orbit * 0.33),
                p(0.376, 0.288, orbit * 0.37),
                p(0.345, 0.231, orbit * 0.82),
                p(0.351, 0.121, orbit * 0.98),
                p(0.373, 0.002, orbit * 0.73),
                p(0.426, -0.035, orbit * 0.15),
                p(0.447, -0.018, -orbit * 0.55),
            ],
            Vec3(-x * 0.256, -0.057, -0.095),
            0.32,
        );
        // Надглазничный валик теряется в лобной кости у переносицы.
        h.tube(
            &[
                p(0.33, 0.338, -0.312),
                p(0.398, 0.34, -0.176),
                p(0.396, 0.343, -0.073),
                p(0.359, 0.312, 0.071),
                p(0.317, 0.264, 0.152),
                p(0.263, 0.22, 0.23),
            ],
            &[0.041, 0.038, 0.029, 0.021, 0.017, 0.004],
            12,
            IVORY,
            false,
        );
        // Височные дуги ограничивают окно для приводящих мышц.
        h.plate(
            x,
            &[
                [-0.808, 0.217, 0.105, 0.159, 0.028],
                [-0.708, 0.304, 0.113, 0.241, 0.068],
                [-0.629, 0.376, 0.168, 0.271, 0.05],
                [-0.548, 0.407, 0.234, 0.309, 0.036],
                [-0.447, 0.396, 0.248, 0.369, 0.053],
                [-0.338, 0.351, 0.213, 0.414, 0.095],
                [-0.26, 0.317, 0.259, 0.394, 0.084],
                [-0.122, 0.266, 0.339, 0.372, 0.021],
            ],
            false,
        );
        h.plate(
            x,
            &[
                [-0.741, 0.276, 0.052, 0.158, 0.032],
                [-0.67, 0.337, -0.015, 0.162, 0.062],
                [-0.564, 0.371, -0.061, 0.091, 0.057],
                [-0.45, 0.351, -0.099, 0.054, 0.077],
                [-0.36, 0.403, -0.084, 0.051, 0.052],
                [-0.24, 0.434, -0.096, 0.016, 0.042],
                [-0.124, 0.424, -0.094, -0.041, 0.027],
                [0.062, 0.379, -0.088, -0.051, 0.02],
            ],
            false,
        );
        // Узкий надвисочный мост от теменной кости до основания рога.
        h.plate(
            x,
            &[
                [-0.526, 0.164, 0.266, 0.354, 0.034],
                [-0.44, 0.231, 0.259, 0.408, 0.101],
                [-0.34, 0.243, 0.295, 0.425, 0.162],
                [-0.236, 0.195, 0.323, 0.398, 0.13],
                [-0.127, 0.148, 0.346, 0.366, 0.08],
            ],
            false,
        );
        // Открытое предглазничное окно. У виверны проём длиннее,
        // у дракона шире кость над передними зубами.
        let front = if wyvern { 0.713 } else { 0.61 };
        h.window(
            [
                p(0.33, 0.007, 0.17),
                p(0.288, 0.17, 0.205),
                p(0.192, 0.274, 0.227),
                p(0.117, 0.249, 0.375),
                p(0.122, 0.193, 0.579),
                p(0.119, 0.158, 0.747),
                p(0.191, 0.052, 0.832),
                p(0.211, -0.127, 0.756),
                p(0.252, -0.117, 0.461),
                p(0.316, -0.092, 0.231),
            ],
            [
                p(0.291, 0.031, 0.295),
                p(0.261, 0.119, 0.291),
                p(0.223, 0.177, 0.327),
                p(0.196, 0.181, 0.385),
                p(0.176, 0.154, 0.467),
                p(0.159, 0.102, front - 0.033),
                p(0.164, 0.061, front),
                p(0.188, 0.011, front - 0.03),
                p(0.228, 0.002, 0.457),
                p(0.276, -0.012, 0.341),
            ],
            Vec3(-x * 0.098, -0.019, -0.009),
            0.81,
        );
        // Парные носовые кости, узкий шов вдоль переносицы.
        h.plate(
            x,
            &[
                [0.111, 0.075, 0.275, 0.314, 0.074],
                [0.239, 0.083, 0.207, 0.298, 0.093],
                [0.353, 0.076, 0.194, 0.268, 0.09],
                [0.486, 0.066, 0.154, 0.238, 0.075],
                [0.636, 0.06, 0.118, 0.214, 0.068],
                [0.743, 0.049, 0.115, 0.197, 0.056],
                [0.834, 0.032, 0.114, 0.166, 0.037],
                [0.963, 0.018, 0.076, 0.107, 0.018],
            ]
            .map(|[z, a, b, c, d]| [z * reach, a, b, c, d]),
            false,
        );
        h.window(
            [
                p(0.209, -0.062, 0.691),
                p(0.17, 0.08, 0.683),
                p(0.093, 0.18, 0.721),
                p(0.017, 0.184, 0.777),
                p(0.003, 0.145, 0.908),
                p(0.002, 0.073, 1.019),
                p(0.013, -0.103, 1.04),
                p(0.141, -0.142, 1.006),
                p(0.205, -0.146, 0.899),
                p(0.226, -0.103, 0.773),
            ],
            [
                p(0.2, 0.012, 0.808),
                p(0.147, 0.089, 0.801),
                p(0.086, 0.136, 0.793),
                p(0.057, 0.139, 0.835),
                p(0.036, 0.101, 0.917),
                p(0.037, 0.05, 0.988),
                p(0.067, -0.009, 1.009),
                p(0.131, -0.035, 0.977),
                p(0.186, -0.039, 0.908),
                p(0.203, -0.017, 0.845),
            ],
            Vec3(-0.073 * x, -0.077, -0.087),
            0.57,
        );
        // Верхняя челюсть расширяется над клыком и переходит в предчелюстную.
        h.plate(
            x,
            &[
                [-0.047, 0.372, -0.086, -0.059, 0.017],
                [0.048, 0.342, -0.103, -0.028, 0.034],
                [0.167, 0.309, -0.134, 0.021, 0.045],
                [0.273, 0.287, -0.157, 0.043, 0.052],
                [0.392, 0.247, -0.163, 0.004, 0.046],
                [0.514, 0.228, -0.154, -0.023, 0.057],
                [0.608, 0.212, -0.174, 0.029, 0.064],
                [0.708, 0.203, -0.166, 0.065, 0.048],
                [0.811, 0.186, -0.185, 0.003, 0.053],
                [0.929, 0.137, -0.183, -0.034, 0.072],
                [0.974, 0.105, -0.177, -0.024, 0.078],
                [1.008, 0.067, -0.17, -0.019, 0.073],
                [1.031, 0.04, -0.159, -0.028, 0.045],
                [1.047, 0.023, -0.13, -0.054, 0.026],
                [1.052, 0.011, -0.096, -0.096, 0.],
            ]
            .map(|[z, a, b, c, d]| [z * reach, a, b, c, d]),
            false,
        );
        // Скуловой гребень переходит в наружную стенку верхней челюсти.
        h.plate(
            x,
            &[
                [-0.145, 0.417, -0.086, -0.064, 0.009],
                [0.012, 0.409, -0.091, -0.049, 0.023],
                [0.131, 0.364, -0.088, -0.014, 0.02],
                [0.25, 0.317, -0.091, 0.009, 0.029],
                [0.316, 0.306, -0.094, -0.02, 0.021],
                [0.473, 0.275, -0.087, -0.071, 0.004],
            ]
            .map(|[z, a, b, c, d]| [z * reach, a, b, c, d]),
            false,
        );
        // Птеригоиды расходятся к квадратным костям. Между нёбными
        // пластинками и зубным рядом оставлены парные подглазничные окна.
        h.plate(
            x,
            &[
                [-0.66, 0.15, -0.09, -0.037, 0.039],
                [-0.51, 0.126, -0.133, -0.065, 0.112],
                [-0.369, 0.122, -0.148, -0.038, 0.102],
                [-0.223, 0.132, -0.149, -0.085, 0.066],
                [-0.092, 0.13, -0.147, -0.102, 0.041],
                [0.124, 0.113, -0.145, -0.089, 0.043],
                [0.259, 0.107, -0.146, -0.092, 0.06],
                [0.44, 0.089, -0.155, -0.11, 0.082],
                [0.67, 0.093, -0.158, -0.109, 0.102],
                [0.83, 0.075, -0.158, -0.089, 0.083],
                [1.023, 0.029, -0.133, -0.087, 0.032],
            ]
            .map(|[z, a, b, c, d]| [z * reach, a, b, c, d]),
            false,
        );
        h.tube(
            &[
                p(0.131, -0.096, -0.308),
                p(0.217, -0.112, -0.358),
                p(0.296, -0.06, -0.455),
            ],
            &[0.05, 0.031, 0.071],
            12,
            IVORY,
            false,
        );
        // У дракона щёчный отросток выдаётся вбок, у виверны вытянут назад.
        let tip = if wyvern {
            p(0.525, 0.176, -1.03)
        } else {
            p(0.652, -0.062, -0.967)
        };
        h.tube(
            &[
                p(0.351, 0.004, -0.394),
                p(0.407, 0.031, -0.533),
                p(0.48, 0.039, -0.688),
                tip,
            ],
            &[0.06, 0.073, 0.045, 0.],
            12,
            IVORY,
            false,
        );
        let hinge = if wyvern { -0.492 } else { -0.429 };
        h.ellipsoid(
            Vec3(0.298 * x, -0.155, hinge),
            Vec3(0.075 * width, 0.062, 0.068),
            20,
            12,
            IVORY,
            true,
        );
        // Венечный отросток и угловая кость. Зубная кость сужается
        // к подбородочному шву. Симфиз не перекрывает дно рта.
        h.plate(
            x,
            &[
                [-0.608, 0.261, -0.186, -0.186, 0.],
                [-0.542, 0.284, -0.224, -0.149, 0.039],
                [-0.455, 0.309, -0.274, -0.133, 0.052],
                [-0.371, 0.328, -0.337, -0.15, 0.053],
                [-0.281, 0.337, -0.37, -0.183, 0.045],
                [-0.155, 0.332, -0.356, -0.21, 0.043],
                [-0.014, 0.309, -0.347, -0.22, 0.052],
                [0.142, 0.28, -0.366, -0.231, 0.055],
                [0.282, 0.247, -0.382, -0.239, 0.053],
                [0.467, 0.213, -0.392, -0.268, 0.047],
                [0.657, 0.173, -0.406, -0.275, 0.045],
                [0.827, 0.136, -0.431, -0.286, 0.053],
                [0.927, 0.091, -0.426, -0.293, 0.067],
                [0.967, 0.052, -0.405, -0.296, 0.062],
                [0.987, 0.039, -0.39, -0.301, 0.049],
                [1.002, 0.023, -0.369, -0.316, 0.029],
                [1.009, 0.012, -0.343, -0.343, 0.],
            ]
            .map(|[z, a, b, c, d]| {
                [
                    z * reach,
                    a,
                    if wyvern { b * 0.83 + c * 0.17 } else { b },
                    c,
                    d,
                ]
            }),
            true,
        );
        h.plate(
            x,
            &[
                [-0.41, 0.314, -0.242, -0.171, 0.029],
                [-0.335, 0.306, -0.283, -0.071, 0.043],
                [-0.296, 0.306, -0.284, -0.041, 0.036],
                [-0.231, 0.319, -0.257, -0.128, 0.032],
                [-0.122, 0.33, -0.241, -0.209, 0.022],
            ]
            .map(|[z, a, b, c, d]| [z * reach, a, b, c, d]),
            true,
        );
        h.tube(
            &[
                p(0.343, -0.29, -0.401),
                p(0.379, -0.316, -0.269),
                p(0.362, -0.324, -0.13),
                p(0.322, -0.321, 0.09),
                p(0.281, -0.347, 0.36),
            ],
            &[0.018, 0.042, 0.03, 0.016, 0.004],
            10,
            IVORY,
            true,
        );
        // Продольный валик зубной кости под рядом альвеол.
        h.tube(
            &[
                p(0.323, -0.279, 0.032),
                p(0.314, -0.29, 0.19),
                p(0.264, -0.314, 0.441),
                p(0.219, -0.327, 0.666),
                p(0.179, -0.343, 0.846),
                p(0.142, -0.348, 0.927),
            ],
            &[0.015, 0.014, 0.01, 0.009, 0.012, 0.004],
            8,
            IVORY,
            true,
        );
        for (i, (z, a, len)) in [
            (0.165, 0.31, 0.079),
            (0.255, 0.292, 0.107),
            (0.346, 0.271, 0.12),
            (0.437, 0.246, 0.092),
            (0.515, 0.23, 0.085),
            (0.694, 0.208, 0.118),
            (0.778, 0.201, 0.124),
            (0.864, 0.19, 0.123),
            (0.928, 0.154, 0.109),
            (0.977, 0.099, 0.097),
            (1.003, 0.034, 0.087),
        ]
        .into_iter()
        .enumerate()
        {
            let base = -0.108 - 0.05 * z;
            let r = if i == 6 { 0.034 } else { 0.027 };
            // Альвеола заглублена в край челюсти, коронка выходит из её воротника.
            h.tube(
                &[
                    p(a * 0.98, base + 0.054, z),
                    p(a, base + 0.009, z),
                    p(a, base - 0.014, z),
                ],
                &[r * 1.42, r * 1.31, r * 1.12],
                10,
                IVORY,
                false,
            );
            h.cone(
                p(a, base, z),
                p(a * 1.025, base - len * 0.88, z - 0.035),
                r,
                10,
                TOOTH,
                false,
            );
            let low = -0.218 - 0.093 * z;
            h.cone(
                p(a * 0.84, low, z - 0.038),
                p(a * 0.77, low + 0.61 * len, z - 0.068),
                r * 0.81,
                10,
                TOOTH,
                true,
            );
        }
    }
    h.tube(
        &[
            Vec3(0., -0.124, -0.4),
            Vec3(0., -0.153, -0.17),
            Vec3(0., -0.131, 0.2),
            Vec3(0., -0.142, 0.54 * reach),
            Vec3(0., -0.127, 0.94 * reach),
        ],
        &[0.045, 0.025, 0.018, 0.029, 0.036],
        12,
        IVORY,
        false,
    );
    if wyvern {
        // Высокий тонкий теменной парус с опорой вдоль всей коробки.
        h.loft_z(
            &[
                (-1.29, 0.67, 0., 0.),
                (-1.04, 0.548, 0.025, 0.072),
                (-0.818, 0.457, 0.046, 0.168),
                (-0.646, 0.401, 0.069, 0.211),
                (-0.37, 0.371, 0.081, 0.182),
                (-0.08, 0.357, 0.065, 0.123),
                (0.228, 0.249, 0.038, 0.068),
                (0.475, 0.209, 0., 0.),
            ],
            16,
            IVORY,
            false,
        );
    } else {
        h.tube(
            &[
                Vec3(0., 0.184, 0.39),
                Vec3(0., 0.283, 0.381),
                Vec3(0., 0.383, 0.329),
                Vec3(0., 0.51, 0.227),
            ],
            &[0.117, 0.089, 0.055, 0.],
            16,
            IVORY,
            false,
        );
        for (z, y, length) in [
            (-0.73, 0.255, 0.205),
            (-0.54, 0.334, 0.229),
            (-0.33, 0.357, 0.168),
        ] {
            h.cone(
                Vec3(0., y, z),
                Vec3(0., y + length, z - 0.21),
                0.097,
                14,
                IVORY,
                false,
            );
        }
    }
    h
}

pub(super) const IVORY: [f32; 3] = [0.96, 0.88, 0.72];
pub(super) const ACCENT: [f32; 3] = [0.42, 1., 0.87];
const TENDON: [f32; 3] = [0.96, 0.81, 0.68];
const PAD: [f32; 3] = [0.48, 0.29, 0.25];
const CARTILAGE: [f32; 3] = [0.72, 0.83, 0.83];
const REDS: [[f32; 3]; 4] = [
    [0.86, 0.29, 0.21],
    [0.69, 0.18, 0.15],
    [0.94, 0.39, 0.27],
    [0.77, 0.23, 0.2],
];

pub(super) fn is_spur(b: &Bone) -> bool {
    b.id.contains("Spur.") || b.id.starts_with("spur.")
}

pub(super) fn is_pelvis(b: &Bone) -> bool {
    matches!(b.shape, Shape::Ilium | Shape::Ischium)
        || b.id.starts_with("pubis.")
        || b.id.starts_with("archPelvis.")
        || b.id.starts_with("ramus.")
        || b.id == "symphysis"
}

struct Surface<'a> {
    tris: &'a mut Vec<Tri>,
    bone: usize,
    color: [f32; 3],
}

impl Surface<'_> {
    // Сечения: центр в локальных осях, две полуоси. Нормали учитывают
    // продольный изгиб и сужение у мест прикрепления.
    fn sweep(&mut self, xf: Xf, sections: &[(Vec3, f32, f32)], sides: usize, muscle: bool) {
        self.sweep_bound(xf, sections, sides, muscle, &[]);
    }

    fn sweep_bound(
        &mut self,
        xf: Xf,
        sections: &[(Vec3, f32, f32)],
        sides: usize,
        muscle: bool,
        bindings: &[(usize, Vec3)],
    ) {
        let axis = mat_vec(xf.r, Vec3(1., 0., 0.));
        let mut circle = [(0., 0.); 24];
        for (j, p) in circle[..sides].iter_mut().enumerate() {
            *p = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
        }
        let mut prev = [(Vec3::default(), Vec3::default()); 24];
        let mut ring = prev;
        for (i, &(p, w, h)) in sections.iter().enumerate() {
            let (owner, axis) = bindings.get(i).copied().unwrap_or((self.bone, axis));
            let (a, aw, ah) = sections[i.saturating_sub(1)];
            let (b, bw, bh) = sections[(i + 1).min(sections.len() - 1)];
            let d = mat_vec(xf.r, b.sub(a));
            let z = axis.cross(d).norm();
            let x = d.cross(z).norm();
            let center = xf_point(xf, p);
            for (j, point) in ring[..sides].iter_mut().enumerate() {
                let (s, c) = circle[j];
                let along = d.add(x.mul(c * (bw - aw))).add(z.mul(s * (bh - ah)));
                let tangent = z.mul(c * h.max(1e-6)).sub(x.mul(s * w.max(1e-6)));
                *point = (
                    center.add(x.mul(c * w)).add(z.mul(s * h)),
                    along.cross(tangent).norm(),
                );
            }
            if i > 0 {
                for j in 0..sides {
                    let k = (j + 1) % sides;
                    let mut color = self.color;
                    if muscle && bindings.is_empty() {
                        let t = if i == 1 || i + 1 == sections.len() {
                            0.67
                        } else if i == 2 || i + 2 == sections.len() {
                            0.18
                        } else {
                            0.
                        };
                        for (v, end) in color.iter_mut().zip(TENDON) {
                            *v = (*v * (1. - t) + end * t) * if j % 2 == 0 { 1. } else { 0.96 };
                        }
                    }
                    let u = j as f32;
                    for (face, uv) in [
                        ([prev[j], ring[j], ring[k]], [u, u, u + 1.]),
                        ([prev[j], ring[k], prev[k]], [u, u + 1., u + 1.]),
                    ] {
                        self.tris.push(Tri {
                            p: face.map(|v| v.0),
                            n: face.map(|v| v.1),
                            material: if muscle && self.color != TENDON {
                                Material::Muscle { color, uv }
                            } else {
                                Material::Solid(color)
                            },
                            bone: owner,
                        });
                    }
                }
            }
            prev = ring;
        }
    }

    // Сечения крыла и чаши не эллиптические. Нормали берём с самой
    // поверхности, чтобы сохранить ямку, перегиб гребня и вырезку чаши.
    fn rings<const N: usize>(&mut self, rings: &[[Vec3; N]], shades: &[f32]) {
        let mut prev = [(Vec3::default(), Vec3::default()); N];
        for (i, row) in rings.iter().enumerate() {
            let mut ring = std::array::from_fn::<_, N, _>(|j| {
                let along =
                    rings[(i + 1).min(rings.len() - 1)][j].sub(rings[i.saturating_sub(1)][j]);
                let contour = if i == 0 {
                    &rings[1]
                } else if i + 1 == rings.len() {
                    &rings[i - 1]
                } else {
                    row
                };
                let across = contour[(j + 1) % N].sub(contour[(j + N - 1) % N]);
                (row[j], along.cross(across.norm()).norm())
            });
            // Схлопнутое кольцо образует одну вершину. Разные нормали
            // в ней давали тёмный клин на дне впадины.
            if row[0] == row[N / 2] {
                let normal = ring
                    .iter()
                    .fold(Vec3::default(), |sum, v| sum.add(v.1))
                    .norm();
                ring.fill((row[0], normal));
            }
            if i > 0 {
                let a = shades.get(i - 1).copied().unwrap_or(1.);
                let b = shades.get(i).copied().unwrap_or(1.);
                for j in 0..N {
                    let k = (j + 1) % N;
                    for (face, shade) in [
                        ([prev[j], ring[j], ring[k]], [a, b, b]),
                        ([prev[j], ring[k], prev[k]], [a, b, a]),
                    ] {
                        if face[0].0 == face[2].0 || face[1].0 == face[2].0 {
                            continue;
                        }
                        self.tris.push(Tri {
                            p: face.map(|v| v.0),
                            n: face.map(|v| v.1),
                            material: if shade == [1.; 3] {
                                Material::Solid(self.color)
                            } else {
                                Material::Cavity(shade)
                            },
                            bone: self.bone,
                        });
                    }
                }
            }
            prev = ring;
        }
    }

    fn ilium(&mut self, xf: Xf, bone: &Bone, kind: &str) {
        let side = if bone.id.ends_with('L') { 1. } else { -1. };
        let r = bone.radius;
        // Поперечная ось в системе крестца при нулевой позе. Применяем
        // дельту самой кости и к чаше, и к крылу при ручном повороте.
        let rest = euler(bone.rest);
        let frame = Xf {
            p: xf_point(xf, Vec3(0., bone.length, 0.)),
            r: mat_mul(xf.r, transpose(rest)),
        };
        let point = |x, y, z| xf_point(frame, Vec3(x * side, y, z).mul(r));
        let winged = matches!(kind, "dragon" | "wyvern");
        let (flare, breadth, reach) = match kind {
            "horse" => (0.95, 1.38, 1.12),
            "dragon" => (0.51, 0.96, 1.0),
            "wyvern" => (0.32, 0.73, 1.23),
            _ => (0.23, 1., 1.),
        };
        // От подвздошного гребня к шейке. У лошади маклок заметно
        // отогнут наружу, у собаки длинная ось крыла ближе к вертикали.
        let sections: [[f32; 5]; 13] = if winged {
            [
                [-1.64, 3.04, 2.12, 0., 0.],
                [-1.68, 2.84, 2.15, 0.42, 0.14],
                [-1.72, 2.56, 2.14, 0.62, 0.19],
                [-1.80, 2.11, 2.09, 0.77, 0.18],
                [-1.91, 1.63, 2.04, 0.89, 0.22],
                [-1.98, 1.18, 1.98, 1.04, 0.32],
                [-1.84, 0.88, 1.83, 0.91, 0.35],
                [-1.50, 0.57, 1.55, 0.68, 0.32],
                [-1.16, 0.33, 1.25, 0.51, 0.31],
                [-0.86, 0.16, 0.97, 0.50, 0.35],
                [-0.69, 0.08, 0.78, 0.65, 0.38],
                [-0.66, 0.01, 0.62, 0.61, 0.26],
                [-0.84, 0.0, 0.49, 0.03, 0.03],
            ]
        } else {
            [
                [-0.19, -3.49, 2.42, 0., 0.],
                [-0.21, -3.42, 2.44, 0.51, 0.11],
                [-0.26, -3.25, 2.45, 0.92, 0.18],
                [-0.34, -3.04, 2.48, 1.08, 0.16],
                [-0.49, -2.63, 2.52, 1.17, 0.19],
                [-0.68, -2.22, 2.47, 1.10, 0.33],
                [-0.76, -1.88, 2.21, 0.92, 0.37],
                [-0.78, -1.54, 1.86, 0.68, 0.33],
                [-0.73, -1.13, 1.49, 0.49, 0.28],
                [-0.66, -0.83, 1.14, 0.45, 0.31],
                [-0.59, -0.57, 0.86, 0.60, 0.37],
                [-0.63, -0.43, 0.65, 0.59, 0.28],
                [-0.80, -0.30, 0.48, 0.03, 0.03],
            ]
        };
        let wing: Vec<_> = smooth_sections(&sections)
            .into_iter()
            .map(|[x, y, z, w, t]| {
                let f = ((z - 1.25_f32) * 0.88).clamp(0., 1.);
                std::array::from_fn::<_, 24, _>(|j| {
                    let (s, c) = (std::f32::consts::TAU * j as f32 / 24.).sin_cos();
                    let a = w * s;
                    let lip = f * a * a;
                    let crest = (1.
                        - ((y.abs() - if winged { 2.68 } else { 3.27 }) / 0.36).powi(2))
                    .max(0.);
                    let tilt = if winged { -0.85 } else { 0.72 };
                    let y = y * (1. + (reach - 1.) * f) + a * tilt * (1. - 0.65 * f);
                    let z = z + a * (0.66 + f * (breadth - 0.66));
                    let x = x + c * (t + 0.067 * crest * w) + lip * 0.42 - a * flare * f;
                    // Шейка примыкает к внешней стенке чаши.
                    let floor = 1.08 - y * y - z * z;
                    point(if floor > 0. { x.min(-floor.sqrt()) } else { x }, y, z)
                })
            })
            .collect();
        self.rings(&wing, &[]);
        // Полулунная поверхность приподнята дорсально и имеет вырезку
        // снизу. Внутренний радиус больше радиуса головки бедра.
        let profile = smooth_sections(&[
            [-1.18, 0., 1.],
            [-1.11, 0.49, 1.],
            [-0.88, 0.82, 1.],
            [-0.54, 1.05, 1.],
            [-0.26, 1.13, 1.],
            [-0.09, 1.08, 1.],
            [-0.03, 0.98, 1.],
            [-0.10, 0.89, 1.],
            [-0.31, 0.83, 0.93],
            [-0.55, 0.68, 0.86],
            [-0.74, 0.46, 0.77],
            [-0.84, 0.26, 0.68],
            [-0.88, 0., 0.61],
        ]);
        let cup: Vec<_> = profile
            .iter()
            .map(|&[x, w, _]| {
                std::array::from_fn::<_, 40, _>(|j| {
                    let (s, c) = (std::f32::consts::TAU * j as f32 / 40.).sin_cos();
                    let notch = (-s * 0.95 + c * 0.31).max(0.).powi(16) * w.min(1.);
                    point(
                        x + w * (0.12 * s - 0.47 * notch),
                        w * c,
                        w * s * (1. - 0.17 * notch),
                    )
                })
            })
            .collect();
        let shades: Vec<_> = profile.iter().map(|row| row[2].min(1.)).collect();
        self.rings(&cup, &shades);
    }

    fn bone(&mut self, xf: Xf, bone: &Bone, insertion: Option<Vec3>, kind: &str) {
        use Shape::*;
        let l = bone.length;
        let r = bone.radius.max(0.0005);
        if l <= 0.00001 {
            self.sweep(
                xf,
                &[
                    (Vec3(0., -r, 0.), 0., 0.),
                    (Vec3::default(), r, r),
                    (Vec3(0., r, 0.), 0., 0.),
                ],
                8,
                false,
            );
            return;
        }
        if bone.id.starts_with("horn.") {
            // Надглазничный рог с расширенным основанием и поперечными гребнями.
            let sections = std::array::from_fn::<_, 31, _>(|i| {
                if i == 0 {
                    return (Vec3(0., -0.44 * r, 0.), 0., 0.);
                }
                if i == 1 {
                    return (Vec3(0., -0.24 * r, 0.), 0.74 * r, 0.82 * r);
                }
                let t = (i - 2) as f32 / 28.;
                let ridge = if i < 20 && i % 3 == 1 { 0.055 } else { 0. };
                let w = r * (1. - t).powf(0.74) * (1.13 + ridge);
                (
                    Vec3(0., l * t, -r * 2.1 * t * (1. - t)),
                    w,
                    w * (1.12 - t * 0.2),
                )
            });
            self.sweep(xf, &sections, 24, false);
            return;
        }
        if bone.curve.is_some() || insertion.is_some() {
            let [a, b] = bone.curve.unwrap_or([[0., l / 3., -r], [0., l * 0.67, -r]]);
            let end = insertion.unwrap_or(Vec3(0., l, 0.));
            let a = Vec3::from(a);
            let b = Vec3::from(b).add(end.sub(Vec3(0., l, 0.)));
            let mut sections = std::array::from_fn::<_, 7, _>(|i| {
                let t = i as f32 / 6.;
                let u = 1. - t;
                let p = a
                    .mul(3. * u * u * t)
                    .add(b.mul(3. * u * t * t))
                    .add(end.mul(t * t * t));
                (p, r * (1.15 - 0.32 * t), r * 0.78)
            });
            if bone.shape == FreeRib {
                sections[5].1 *= 0.65;
                sections[5].2 *= 0.65;
                sections[6] = (end, 0., 0.);
            }
            self.sweep(xf, &sections, 7, false);
            return;
        }
        // Продольные профили в долях длины и радиуса. У лопатки
        // расширяется пластина, у трубчатой кости — суставные концы.
        let profile: &[[f32; 4]] = match bone.shape {
            Humerus => &[
                [-0.11, 0., 0., 0.],
                [-0.055, 0.96, 1.03, -0.08],
                [0.045, 1.31, 1.4, -0.15],
                [0.19, 1.08, 1.26, -0.24],
                [0.39, 0.87, 0.99, -0.19],
                [0.62, 0.68, 0.75, 0.13],
                [0.84, 0.98, 0.91, 0.18],
                [0.95, 1.23, 1.1, 0.],
                [1.035, 0.78, 0.67, -0.1],
                [1.07, 0., 0., 0.],
            ],
            Femur => &[
                [-0.1, 0., 0., 0.],
                [-0.04, 0.92, 0.89, 0.],
                [0.04, 1.28, 1.12, 0.],
                [0.18, 1.01, 0.88, 0.06],
                [0.36, 0.84, 0.79, 0.],
                [0.6, 0.68, 0.74, -0.2],
                [0.78, 0.86, 0.94, -0.21],
                [0.9, 1.17, 1.31, -0.09],
                [0.99, 1.15, 1.04, 0.08],
                [1.06, 0., 0., 0.1],
            ],
            Tibia => &[
                [-0.06, 0., 0., 0.],
                [0., 1.48, 1.27, 0.],
                [0.1, 1.24, 1.45, -0.36],
                [0.24, 0.94, 1.12, -0.38],
                [0.48, 0.72, 0.8, -0.13],
                [0.74, 0.71, 0.74, 0.12],
                [0.91, 0.96, 0.94, 0.07],
                [0.99, 1.14, 1.11, 0.],
                [1.04, 0., 0., 0.],
            ],
            Patella => &[
                [-0.03, 0., 0., 0.],
                [0.1, 0.81, 0.59, 0.],
                [0.31, 1.1, 0.8, -0.12],
                [0.55, 1., 0.73, -0.17],
                [0.86, 0.53, 0.49, -0.06],
                [1.03, 0., 0., 0.],
            ],
            Sternum => &[
                [-0.025, 0., 0., 0.],
                [0.03, 0.53, 0.88, 0.],
                [0.19, 0.66, 1.37, -0.22],
                [0.41, 0.95, 1.19, -0.32],
                [0.72, 1.26, 0.84, -0.15],
                [0.91, 1.48, 0.53, 0.],
                [1.04, 0., 0., 0.],
            ],
            Ischium => &[
                [-0.035, 0., 0., 0.],
                [0., 0.52, 0.97, 0.],
                [0.09, 0.76, 1.35, 0.15],
                [0.22, 0.63, 1.38, 0.29],
                [0.39, 0.48, 0.93, 0.15],
                [0.59, 0.57, 0.79, -0.08],
                [0.78, 0.94, 0.83, -0.19],
                [0.89, 0.98, 1.04, -0.09],
                [0.96, 0.94, 1.18, 0.06],
                [1.01, 0.72, 1.02, 0.17],
                [1.055, 0.52, 0.65, 0.21],
                [1.08, 0., 0., 0.19],
            ],
            _ if bone.id == "symphysis" => &[
                [-0.09, 0., 0., 0.],
                [-0.015, 1.13, 0.62, 0.],
                [0.065, 1.42, 0.72, 0.],
                [0.17, 1.31, 0.62, 0.],
                [0.45, 0.74, 0.49, -0.16],
                [0.77, 0.97, 0.51, -0.1],
                [0.92, 1.43, 0.69, 0.],
                [1.01, 1.21, 0.61, 0.],
                [1.07, 0., 0., 0.],
            ],
            _ if bone.id.starts_with("pubis.")
                || bone.id.starts_with("archPelvis.")
                || bone.id.starts_with("ramus.") =>
            {
                &[
                    [-0.032, 0., 0., 0.],
                    [0.03, 0.92, 0.62, 0.],
                    [0.17, 1.14, 0.71, -0.14],
                    [0.38, 0.86, 0.56, -0.33],
                    [0.57, 0.83, 0.54, -0.35],
                    [0.76, 0.92, 0.55, -0.18],
                    [0.89, 1.04, 0.58, -0.05],
                    [0.98, 0.86, 0.52, 0.],
                    [1.06, 0., 0., 0.],
                ]
            }
            Short => &[
                [-0.08, 0., 0., 0.],
                [0.01, 0.74, 1.05, 0.],
                [0.26, 0.98, 1.42, 0.12],
                [0.69, 0.94, 1.36, 0.19],
                [0.94, 0.81, 1.17, 0.06],
                [1.03, 0., 0., 0.],
            ],
            Cartilage | Rib => &[
                [-0.06, 0.65, 0.68, 0.],
                [0.12, 1., 0.91, 0.],
                [0.6, 0.88, 0.73, 0.18],
                [1.05, 0.79, 0.68, 0.],
            ],
            Blade => &[
                [-0.06, 0., 0., -0.3],
                [0., 0.23, 1.92, -0.22],
                [0.08, 0.32, 2.7, 0.],
                [0.18, 0.34, 2.97, 0.14],
                [0.4, 0.38, 2.35, 0.36],
                [0.64, 0.41, 1.35, 0.3],
                [0.85, 0.53, 0.76, 0.],
                [0.96, 0.95, 1.05, 0.],
                [1.04, 0., 0., 0.],
            ],
            Ilium => return self.ilium(xf, bone, kind),
            Sacrum => &[
                [-0.015, 0.28, 0.34, 0.],
                [0.025, 1.19, 0.65, 0.],
                [0.09, 1.85, 0.7, 0.],
                [0.17, 1.83, 0.64, 0.],
                [0.27, 0.89, 0.59, 0.],
                [0.42, 0.68, 0.57, 0.],
                [0.62, 0.56, 0.5, 0.],
                [0.86, 0.47, 0.42, 0.],
                [0.98, 0.56, 0.45, 0.],
                [1.035, 0., 0., 0.],
            ],
            Vertebra | Caudal => &[
                [-0.09, 0., 0., 0.],
                [0., 0.84, 0.78, 0.],
                [0.11, 0.94, 0.85, 0.],
                [0.32, 0.77, 0.83, -0.1],
                [0.66, 0.66, 0.7, 0.],
                [0.87, 0.84, 0.81, 0.],
                [1., 0.83, 0.76, 0.],
                [1.08, 0., 0., 0.],
            ],
            Claw => &[
                [-0.03, 0., 0., 0.],
                [0.04, 1.12, 1.23, 0.],
                [0.35, 0.84, 0.92, -0.55],
                [0.73, 0.42, 0.5, -0.44],
                [1., 0., 0., 0.],
            ],
            Spine => &[
                [0., 1., 1.55, 0.],
                [0.19, 1.15, 1.56, 0.],
                [0.56, 0.64, 1.14, 0.12],
                [0.9, 0.53, 0.95, 0.12],
                [0.97, 0.71, 1.05, 0.],
                [1., 0., 0., 0.],
            ],
            Hoof => {
                // У копытной кости ось наклонена на 15° к подошве. Сечения идут
                // от плоской подошвы через опорный край к венчику.
                let base = xf_mul(xf, rot_x(-105.), Vec3::default());
                self.sweep(
                    base,
                    &[
                        (Vec3(0., -0.831 * l, 0.15 * l), 0., 0.),
                        (Vec3(0., -0.8305 * l, 0.15 * l), 1.09 * r, 0.76 * l),
                        (Vec3(0., -0.83 * l, 0.15 * l), 1.36 * r, 0.96 * l),
                        (Vec3(0., -0.826 * l, 0.15 * l), 1.49 * r, 1.06 * l),
                        (Vec3(0., -0.71 * l, 0.15 * l), 1.51 * r, 1.08 * l),
                        (Vec3(0., -0.24 * l, 0.10 * l), 1.31 * r, 0.89 * l),
                        (Vec3(0., 0.13 * l, 0.), 1.14 * r, 0.68 * l),
                        (Vec3(0., 0.27 * l, 0.), 0.94 * r, 0.53 * l),
                        (Vec3(0., 0.31 * l, 0.), 0., 0.),
                    ],
                    16,
                    false,
                );
                return;
            }
            Keel => &[
                [0., 0., 0., 0.],
                [0.12, 1.35, 1.35, 0.],
                [0.38, 1.27, 1.89, -0.8],
                [0.9, 0.75, 0.8, 0.],
                [1., 0., 0., 0.],
            ],
            Toe => &[
                [0., 0., 0., 0.],
                [0.12, 1., 0.9, -0.18],
                [0.47, 0.7, 0.73, -1.05],
                [0.59, 1.12, 1., -1.1],
                [0.75, 0.83, 0.78, -0.93],
                [0.92, 0.71, 0.75, -0.25],
                [1.12, 0., 0., 0.24],
            ],
            _ => &[
                [-0.06, 0., 0., 0.],
                [0., 1.12, 1., 0.],
                [0.08, 1.19, 1.12, 0.],
                [0.23, 0.74, 0.78, 0.08],
                [0.56, 0.58, 0.66, 0.15],
                [0.82, 0.72, 0.68, 0.],
                [0.94, 1.08, 0.97, 0.],
                [1., 1., 0.78, 0.],
                [1.05, 0., 0., 0.],
            ],
        };
        let side = if bone.id.ends_with('L') { 1. } else { -1. };
        if bone.shape == Sacrum || is_pelvis(bone) || is_spur(bone) {
            // На широких концах ветвей наклон поперечного сечения вслед
            // за изгибом оси заворачивал край внутрь соседнего кольца.
            let rings: Vec<_> = smooth_sections(profile)
                .into_iter()
                .map(|[t, w, h, d]| {
                    std::array::from_fn::<_, 16, _>(|j| {
                        let (s, c) = (std::f32::consts::TAU * j as f32 / 16.).sin_cos();
                        xf_point(xf, Vec3(c * w * r, t * l, (d + s * h) * r))
                    })
                })
                .collect();
            self.rings(&rings, &[]);
        } else {
            let mut sections = [(Vec3::default(), 0., 0.); 12];
            for (out, &[t, w, h, d]) in sections.iter_mut().zip(profile) {
                *out = (Vec3(0., t * l, d * r), w.max(0.005) * r, h.max(0.005) * r);
            }
            if bone.shape == Femur {
                // Вертел и диафиз латеральнее головки. Шейка сходит к оси колена.
                for (p, w, h) in sections.iter_mut().take(6) {
                    p.0 = side * r * (1. - p.1 / l / 0.6).max(0.) * 0.85;
                    *w *= 0.84;
                    *h *= 0.84;
                }
            }
            self.sweep(xf, &sections[..profile.len()], 10, false);
        }
        // Парные мыщелки формируют блок сустава. На бедре снаружи
        // выступает большой вертел, с внутренней стороны — головка.
        if matches!(bone.shape, Humerus | Femur) {
            for sign in [-1., 1.] {
                let x = sign * r * 0.56;
                self.sweep(
                    xf,
                    &[
                        (Vec3(x, l - 1.55 * r, 0.), 0., 0.),
                        (Vec3(x, l - 0.73 * r, 0.26 * r), 0.66 * r, 1.06 * r),
                        (Vec3(x, l, 0.31 * r), 0.64 * r, 0.94 * r),
                        (Vec3(x, l + 0.49 * r, 0.31 * r), 0.48 * r, 0.62 * r),
                        (Vec3(x, l + 0.72 * r, 0.31 * r), 0., 0.),
                    ],
                    10,
                    false,
                );
                if bone.shape == Femur {
                    let outer = (sign > 0.) == bone.id.ends_with('L');
                    if !outer {
                        let head = [
                            (-0.8, 0.),
                            (-0.68, 0.4),
                            (-0.4, 0.68),
                            (0., 0.8),
                            (0.4, 0.68),
                            (0.68, 0.4),
                            (0.8, 0.),
                        ]
                        .map(|(y, w)| (Vec3(0., y * r, 0.), w * r, w * r));
                        self.sweep(xf, &head, 16, false);
                        continue;
                    }
                    let x = x * 2.35;
                    let h = 1.28 * r;
                    self.sweep(
                        xf,
                        &[
                            (Vec3(x, -h, 0.), 0., 0.),
                            (Vec3(x, -h * 0.68, 0.), 0.51 * r, 0.64 * r),
                            (Vec3(x, 0., 0.), 0.74 * r, 0.88 * r),
                            (Vec3(x * 0.74, r, 0.), 0.66 * r, 0.73 * r),
                            (Vec3(x * 0.42, r * 2., 0.), 0., 0.),
                        ],
                        10,
                        false,
                    );
                }
            }
        }
        if bone.shape == Sacrum {
            let count = match kind {
                "dog" => 3,
                "horse" => 5,
                _ => 4,
            };
            // Сросшиеся поперечные отростки ограничивают с боков
            // парные крестцовые отверстия. Каналы остаются сквозными.
            for s in [-1., 1.] {
                let rail = [
                    (0.055, 0.82, 0., 0.),
                    (0.10, 1.39, 0.36, 0.42),
                    (0.16, 1.55, 0.39, 0.43),
                    (0.23, 1.49, 0.33, 0.32),
                    (0.32, 1.33, 0.24, 0.24),
                    (0.43, 1.22, 0.32, 0.27),
                    (0.54, 1.06, 0.24, 0.24),
                    (0.67, 0.89, 0.18, 0.17),
                    (0.78, 0.72, 0.25, 0.18),
                    (0.87, 0.61, 0.18, 0.14),
                    (0.96, 0.39, 0., 0.),
                ]
                .map(|(u, x, a, b)| (Vec3(s * x * r, l * u, 0.08 * r), a * r, b * r));
                self.sweep(xf, &rail, 16, false);
                for i in 1..count {
                    let u = (i as f32 + 0.46) / count as f32;
                    let root = xf_mul(xf, rot_z(-90. * s), Vec3(0., l * u, 0.08 * r));
                    let span = r * (0.44 + 1.62 * (1. - u).powf(1.3));
                    let a = l / count as f32;
                    self.sweep(
                        root,
                        &[
                            (Vec3::default(), a * 0.49, r * 0.35),
                            (Vec3(0., 0.46 * span, 0.), a * 0.34, r * 0.32),
                            (Vec3(0., 0.8 * span, 0.08 * r), a * 0.27, r * 0.21),
                            (Vec3(0., span, 0.), a * 0.26, r * 0.13),
                            (Vec3(0., span + r * 0.12, 0.), 0., 0.),
                        ],
                        14,
                        false,
                    );
                }
            }
            for j in 0..count {
                let base = xf_mul(
                    xf,
                    rot_x(77.),
                    Vec3(0., l * ((0.47 + j as f32) / count as f32), 0.4 * r),
                );
                let height = r * (1.25 - 0.14 * j as f32);
                self.sweep(
                    base,
                    &[
                        (Vec3::default(), r * 0.39, l * 0.108),
                        (Vec3(0., height * 0.38, 0.), r * 0.24, l * 0.081),
                        (Vec3(0., height * 0.74, 0.), r * 0.14, l * 0.052),
                        (Vec3(0., height * 0.94, 0.), r * 0.18, l * 0.055),
                        (Vec3(0., height, 0.), r * 0.14, l * 0.048),
                        (Vec3(0., height * 1.04, 0.), 0., 0.),
                    ],
                    12,
                    false,
                );
            }
        }
        if matches!(bone.shape, Vertebra | Caudal) {
            let [span, height] = bone
                .processes
                .unwrap_or([if bone.shape == Vertebra { 2.1 } else { 1.26 }, 0.]);
            // У млекопитающих и крылатых цепь хвоста идёт от крестца
            // назад. У змеи весь ряд, включая хвост, идёт к голове.
            let dorsal = if bone.shape == Caudal && bone.id.starts_with("tail") {
                1.
            } else {
                -1.
            };
            if height > 0. {
                let arch = xf_mul(
                    xf,
                    rot_x(dorsal * 90.),
                    Vec3(0., l * 0.52, dorsal * 0.42 * r),
                );
                self.sweep(
                    arch,
                    &[
                        (Vec3::default(), r * 0.81, l * 0.41),
                        (Vec3(0., r * 0.54, 0.), r * 0.63, l * 0.45),
                        (Vec3(0., r * height * 0.78, -l * 0.11), r * 0.22, l * 0.3),
                        (Vec3(0., r * height, -l * 0.16), r * 0.17, l * 0.24),
                        (Vec3(0., r * height * 1.04, -l * 0.16), 0., 0.),
                    ],
                    7,
                    false,
                );
            }
            for side in [-1., 1.] {
                let base = xf_mul(xf, rot_z(side * 73.), Vec3(0., l * 0.38, dorsal * 0.39 * r));
                self.sweep(
                    base,
                    &[
                        (Vec3::default(), l * 0.32, r * 0.48),
                        (
                            Vec3(0., r * span * 0.72, dorsal * r * 0.21),
                            l * 0.27,
                            r * 0.22,
                        ),
                        (Vec3(0., r * span, dorsal * r * 0.33), l * 0.16, r * 0.11),
                        (Vec3(0., r * span * 1.04, dorsal * r * 0.34), 0., 0.),
                    ],
                    6,
                    false,
                );
            }
        }
        if bone.shape == Blade {
            let ridge = xf_mul(
                xf,
                rot_x(0.),
                Vec3(
                    if bone.id.ends_with('L') {
                        r * 0.31
                    } else {
                        -r * 0.31
                    },
                    0.,
                    0.,
                ),
            );
            self.sweep(
                ridge,
                &[
                    (Vec3(0., 0.06 * l, 0.), r * 0.19, r * 0.14),
                    (Vec3(0., 0.42 * l, 0.), r * 0.54, r * 0.25),
                    (Vec3(0., 0.72 * l, 0.), r * 0.48, r * 0.17),
                    (Vec3(0., 0.91 * l, 0.), r * 0.12, r * 0.12),
                ],
                6,
                false,
            );
        }
    }
}

pub(super) fn build_mesh(rig: &Rig, world: &[Xf]) -> (Vec<Tri>, usize) {
    let mut tris = Vec::with_capacity(rig.bones.len() * 140 + rig.muscles.len() * 200);
    for (i, bone) in rig.bones.iter().enumerate() {
        if bone.shape == Shape::Head && rig.head_mesh.is_some() {
            continue;
        }
        let color = if bone.shape == Shape::Cartilage {
            CARTILAGE
        } else {
            IVORY
        };
        let insertion = bone.insertion.as_ref().and_then(|(id, offset)| {
            let joint = world[rig.bone_index(id)?];
            Some(world[i].local(xf_point(joint, (*offset).into())))
        });
        Surface {
            tris: &mut tris,
            bone: i,
            color,
        }
        .bone(world[i], bone, insertion, &rig.id);
    }
    if let Some(head) = &rig.head_mesh {
        let points: Vec<_> = head
            .vertices
            .iter()
            .zip(&head.normals)
            .map(|(&(i, p), &n)| (xf_point(world[i], p), mat_vec(world[i].r, n)))
            .collect();
        for (fi, &face) in head.faces.iter().enumerate() {
            let p = face.map(|i| points[i].0);
            let bone = head.vertices[face[0]].0;
            tris.push(Tri {
                p,
                n: face.map(|i| points[i].1),
                material: head.materials[fi],
                bone,
            });
        }
    }
    let split = tris.len();
    for (j, m) in rig.muscles.iter().enumerate() {
        let Some(i) = rig.bone_index(&m.bone) else {
            continue;
        };
        if !m.sections.is_empty() {
            let mut sections = Vec::with_capacity(m.sections.len());
            let mut bindings = Vec::with_capacity(m.sections.len());
            for (id, offset, w, h) in &m.sections {
                let Some(k) = rig.bone_index(id) else { break };
                sections.push((xf_point(world[k], (*offset).into()), *w, *h));
                bindings.push((k, mat_vec(world[k].r, Vec3(1., 0., 0.))));
            }
            if sections.len() == m.sections.len() {
                Surface {
                    tris: &mut tris,
                    bone: i,
                    color: if m.pad {
                        PAD
                    } else if m.tendon {
                        TENDON
                    } else {
                        [0.69, 0.215, 0.17]
                    },
                }
                .sweep_bound(
                    Xf {
                        r: rot_x(0.),
                        p: Vec3::default(),
                    },
                    &sections,
                    16,
                    !m.pad,
                    &bindings,
                );
            }
            continue;
        }
        let xf = xf_mul(world[i], euler(m.rest), m.offset.into());
        let [w, l, h] = m.radii.map(|v| v.abs().max(0.0005));
        let start = xf_point(xf, Vec3(0., -l, 0.));
        let end = m
            .insertion
            .as_ref()
            .and_then(|(id, offset)| {
                rig.bone_index(id)
                    .map(|k| xf_point(world[k], (*offset).into()))
            })
            .unwrap_or_else(|| xf_point(xf, Vec3(0., l, 0.)));
        let d = xf.local(end).sub(Vec3(0., -l, 0.));
        let scale = (2. * l / d.len().max(0.0001)).sqrt().clamp(0.76, 1.3);
        let color = if m.tendon { TENDON } else { REDS[j % 4] };
        let profile = if m.tendon {
            [0., 0.7, 0.88, 0.96, 1., 0.9, 0.86, 0.7, 0.]
        } else {
            [0., 0.46, 0.81, 0.98, 1., 0.83, 0.53, 0.24, 0.]
        };
        let sections = std::array::from_fn::<_, 9, _>(|k| {
            let t = [0., 0.06, 0.18, 0.36, 0.54, 0.72, 0.86, 0.95, 1.][k];
            let r = profile[k] * scale;
            (
                d.mul(t).add(Vec3(0., 0., h * t * (1. - t) * 0.46)),
                w * r,
                h * r,
            )
        });
        Surface {
            tris: &mut tris,
            bone: i,
            color,
        }
        .sweep(Xf { p: start, r: xf.r }, &sections, 14, true);
    }
    if rig.patagium {
        for side in ["L", "R"] {
            wing_membrane(&mut tris, rig, world, side);
        }
    }
    (tris, split)
}

// Перепонка натянута между фалангами. Задний край провисает между кончиками пальцев.
pub(super) fn wing_membrane(
    tris: &mut Vec<Tri>,
    rig: &Rig,
    world: &[Xf],
    side: &str,
) -> Option<()> {
    let wrist = rig.bone_index(&format!("radius.{side}"))?;
    let elbow = world[wrist].p;
    let arm = rig.bone_index(&format!("wing.{side}"))?;
    let shoulder = world[arm].p;
    let mut previous = [
        xf_point(world[wrist], Vec3(0., rig.bones[wrist].length, 0.)),
        elbow,
        shoulder,
        world[rig.bone_index("spine2")?].p,
    ];
    // Передняя перепонка замыкает просвет между плечом и предплечьем.
    // При сгибании локтя свободный край втягивается вместе с ним.
    let hand = previous[0];
    let span = hand.sub(shoulder);
    let bend = elbow.sub(shoulder.add(hand).mul(0.5));
    let normal = span
        .cross(bend)
        .norm()
        .mul(if side == "L" { 1. } else { -1. });
    let edge = |t: f32| {
        shoulder
            .add(span.mul(t))
            .add(bend.mul(0.56 * t * (1. - t)))
            .add(normal.mul(0.18 * bend.len() * t * (1. - t)))
    };
    for j in 0..10 {
        let a = edge(j as f32 / 10.);
        let b = edge((j + 1) as f32 / 10.);
        let n = b.sub(a).cross(elbow.sub(a)).norm();
        tris.push(Tri {
            p: [elbow, a, b],
            n: [n; 3],
            material: Material::Solid([0.59, 0.26, 0.19]),
            bone: if j < 5 { arm } else { wrist },
        });
    }
    for finger in (2..=5).rev() {
        let mut ray = previous;
        let mut owners = [wrist; 3];
        for (part, owner) in owners.iter_mut().enumerate() {
            let i = rig.bone_index(&format!("digit{finger}_{part}.{side}"))?;
            *owner = i;
            ray[part + 1] = xf_point(world[i], Vec3(0., rig.bones[i].length, 0.));
        }
        // Выпуклость меняется с расстоянием между пальцами и поворачивается вместе с ними.
        let mut grid = [[Vec3::default(); 11]; 4];
        for (k, row) in grid.iter_mut().enumerate() {
            let across = ray[k].sub(previous[k]);
            let along = ray[k].add(previous[k]).mul(0.5).sub(ray[0]);
            let normal = along
                .cross(across)
                .norm()
                .mul(if side == "L" { -1. } else { 1. });
            let bow = normal.mul(0.085 * across.len());
            let inset = if k == 3 {
                along.mul(0.105)
            } else {
                Vec3::default()
            };
            for (j, p) in row.iter_mut().enumerate() {
                let t = j as f32 / 10.;
                *p = previous[k]
                    .add(across.mul(t))
                    .add(bow.sub(inset).mul(4. * t * (1. - t)));
            }
        }
        let vertex = |k: usize, j: usize| {
            let across = grid[k.max(1)][(j + 1).min(10)].sub(grid[k.max(1)][j.saturating_sub(1)]);
            let along = grid[(k + 1).min(3)][j].sub(grid[k.saturating_sub(1)][j]);
            (grid[k][j], along.cross(across).norm())
        };
        for (k, bone) in owners.into_iter().enumerate() {
            for j in 0..10 {
                let a = vertex(k, j);
                let b = vertex(k + 1, j);
                let c = vertex(k + 1, j + 1);
                let d = vertex(k, j + 1);
                for face in [[a, b, c], [a, c, d]]
                    .into_iter()
                    .take(if k == 0 { 1 } else { 2 })
                {
                    tris.push(Tri {
                        p: face.map(|v| v.0),
                        n: face.map(|v| v.1),
                        material: Material::Solid([0.59, 0.26, 0.19]),
                        bone,
                    });
                }
            }
        }
        previous = ray;
    }
    Some(())
}

#[test]
fn weight_bearing_surfaces_clear_the_ground() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    let rigs = load_rigs(&dir);
    for id in ["horse", "dog"] {
        let rig = rigs.iter().find(|r| r.id == id).unwrap();
        let mut contacts = vec![0; rig.bones.len()];
        for leg in ["HL", "FL", "HR", "FR"] {
            if id == "horse" {
                contacts[rig.bone_index(&format!("hoof.{leg}")).unwrap()] = 1;
            } else {
                for digit in 2..=5 {
                    // Основная подушечка лапы также привязана к третьему пальцу.
                    contacts[rig.bone_index(&format!("toe{digit}.{leg}")).unwrap()] =
                        if digit == 3 { 2 } else { 1 };
                }
            }
        }
        for (name, stance, starts) in GAITS {
            let i = rig.animations.iter().position(|a| a.id == name).unwrap();
            for step in 0..64 {
                let pose = rig.sample_animation(i, rig.animations[i].duration * step as f32 / 64.);
                let (tris, split) = build_mesh(rig, &world_transforms(rig, &pose));
                let mut checked = vec![0; rig.bones.len()];
                for t in &tris {
                    assert!(
                        t.p.iter().all(|p| p.1 >= -0.001),
                        "{id} {name} {} {step}: {:?}",
                        rig.bones[t.bone].id,
                        t.p
                    );
                }
                let layer = if id == "horse" {
                    &tris[..split]
                } else {
                    &tris[split..]
                };
                for surface in layer.chunk_by(|a, b| a.bone == b.bone && a.material == b.material) {
                    let t = &surface[0];
                    let bone = &rig.bones[t.bone];
                    if bone.shape != Shape::Hoof && t.material != Material::Solid(PAD) {
                        continue;
                    }
                    checked[t.bone] += 1;
                    let leg = ["HL", "FL", "HR", "FR"]
                        .iter()
                        .position(|leg| bone.id.ends_with(leg))
                        .unwrap();
                    let phase = (step + 64 - starts[leg] * 2) % 64;
                    let y = surface
                        .iter()
                        .flat_map(|t| t.p)
                        .map(|p| p.1)
                        .fold(f32::INFINITY, f32::min);
                    if phase <= 2 * stance {
                        assert!(y < 0.003, "{id} {name} {} {step}: {y}", bone.id);
                    } else if phase == 32 + stance {
                        assert!(y > 0.02, "{id} {name} {} {step}: {y}", bone.id);
                    }
                }
                assert_eq!(checked, contacts);
            }
        }
    }
}

#[test]
fn planted_hoof_has_a_broad_flat_rim() {
    let rigs = load_rigs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy"));
    let rig = rigs.iter().find(|r| r.id == "horse").unwrap();
    let (tris, split) = build_mesh(rig, &world_transforms(rig, &Pose::default()));
    for (i, b) in rig
        .bones
        .iter()
        .enumerate()
        .filter(|(_, b)| b.shape == Shape::Hoof)
    {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for p in tris[..split]
            .iter()
            .filter(|t| t.bone == i)
            .flat_map(|t| t.p)
            .filter(|p| p.1.abs() < 0.001)
        {
            for (k, x) in [p.0, p.2].into_iter().enumerate() {
                min[k] = min[k].min(x);
                max[k] = max[k].max(x);
            }
        }
        assert!(max[0] - min[0] > 0.1 && max[1] - min[1] > 0.12, "{}", b.id);
    }
}

#[test]
fn snake_belly_and_tail_rest_on_the_ground_throughout_the_wave() {
    let rigs = load_rigs(&Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy"));
    let rig = rigs.iter().find(|r| r.id == "snake").unwrap();
    let supports = ["v3", "v15", "v30", "v75", "v120"].map(|id| rig.bone_index(id).unwrap());
    for (i, clip) in rig.animations.iter().enumerate() {
        for step in 0..32 {
            let pose = rig.sample_animation(i, clip.duration * step as f32 / 32.);
            let world = world_transforms(rig, &pose);
            let (tris, split) = build_mesh(rig, &world);
            let mut floors = vec![f32::INFINITY; rig.bones.len()];
            for (j, t) in tris.iter().enumerate() {
                for p in t.p {
                    assert!(
                        p.1 >= -0.001,
                        "{} {step} {}: {}",
                        clip.id,
                        rig.bones[t.bone].id,
                        p.1
                    );
                    if j >= split {
                        floors[t.bone] = floors[t.bone].min(p.1);
                    }
                }
            }
            for b in supports {
                assert!(
                    floors[b] < 0.004,
                    "{} {step} {}: {}",
                    clip.id,
                    rig.bones[b].id,
                    floors[b]
                );
            }
        }
    }
}

#[test]
fn flight_keeps_the_forearm_and_leading_membrane_attached() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    let rigs = load_rigs(&dir);
    for id in ["dragon", "wyvern"] {
        let rig = rigs.iter().find(|r| r.id == id).unwrap();
        assert!(rig.patagium);
        let clip = rig
            .animations
            .iter()
            .position(|a| a.id == "flight")
            .unwrap();
        for step in 0..16 {
            let phase = step as f32 / 16.;
            let pose = rig.sample_animation(clip, rig.animations[clip].duration * phase);
            let world = world_transforms(rig, &pose);
            for side in ["L", "R"] {
                let index = |id: &str| rig.bone_index(&format!("{id}.{side}")).unwrap();
                let tip = |i: usize| xf_point(world[i], Vec3(0., rig.bones[i].length, 0.));
                let wrist = tip(index("radius"));
                assert!(tip(index("ulna")).sub(wrist).len() < 1e-4);
                let base = index("metacarpal1");
                let finger = index("digit1_0");
                let claw = index("thumb");
                assert!(world[base].p.sub(wrist).len() < 1e-4);
                assert!(world[finger].p.sub(tip(base)).len() < 1e-4);
                assert!(world[claw].p.sub(tip(finger)).len() < 1e-4);
                let reach = tip(claw).sub(wrist).len();
                assert!((0.18..0.27).contains(&reach), "{id} {side} {step}: {reach}");
                let mut previous = None::<Vec3>;
                for finger in 2..=5 {
                    let ray = tip(index(&format!("digit{finger}_2"))).sub(wrist);
                    if let Some(other) = previous {
                        assert!(other.cross(ray).len() > 0.1);
                    }
                    previous = Some(ray);
                }
                let mut membrane = Vec::new();
                wing_membrane(&mut membrane, rig, &world, side).unwrap();
                let elbow = world[index("radius")].p;
                let shoulder = world[index("wing")].p;
                let mut last = shoulder;
                for face in membrane.iter().take_while(|t| t.p[0] == elbow) {
                    assert!(face.p[1].sub(last).len() < 1e-5);
                    assert!(face.p[1].sub(elbow).cross(face.p[2].sub(elbow)).len() > 1e-5);
                    last = face.p[2];
                }
                assert!(last.sub(wrist).len() < 1e-5);
            }
        }
    }
}

#[test]
fn muscle_sections_stay_in_order_across_moving_joints() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    for mut rig in load_rigs(&dir).into_iter().filter(|r| r.id != "demo") {
        rig.patagium = false;
        rig.muscles.retain(|m| {
            m.sections.last().is_some_and(|(end, ..)| {
                (m.bone == "skull" && end.starts_with("jaw"))
                    || (m.bone.starts_with('L')
                        && (end.starts_with("humerus.") || end.starts_with("femur.")))
            })
        });
        if matches!(rig.id.as_str(), "horse" | "dog") {
            for limb in ["humerus.FL", "humerus.FR", "femur.HL", "femur.HR"] {
                assert!(rig
                    .muscles
                    .iter()
                    .any(|m| m.sections.last().unwrap().0 == limb));
            }
        }
        for side in [-1., 1.] {
            let jaw = match (rig.id.as_str(), side > 0.) {
                ("snake", true) => "jaw.L",
                ("snake", false) => "jaw.R",
                _ => "jaw",
            };
            assert!(
                rig.muscles.iter().any(|m| {
                    m.bone == "skull"
                        && m.sections.len() >= 5
                        && m.sections[0].1[0] * side > 0.
                        && m.sections.last().unwrap().0 == jaw
                }),
                "{}",
                rig.id
            );
        }
        for (i, clip) in rig.animations.iter().enumerate() {
            for step in 0..32 {
                let pose = rig.sample_animation(i, clip.duration * step as f32 / 32.);
                let (tris, split) = build_mesh(&rig, &world_transforms(&rig, &pose));
                // Противоположные вершины дают центр кольца. При складке один
                // из продольных краёв идёт против направления между центрами.
                let (strips, remainder) = tris[split..].as_chunks::<32>();
                assert!(remainder.is_empty() && !strips.is_empty());
                for strip in strips {
                    let edge = |j: usize| strip[j].p[1].sub(strip[j].p[0]);
                    let along = edge(0).add(edge(16));
                    assert!(
                        (0..32).step_by(2).all(|j| edge(j).dot(along) > 0.),
                        "{} {} {step} {}",
                        rig.id,
                        clip.id,
                        rig.bones[strip[0].bone].id
                    );
                }
            }
        }
    }
}

#[test]
fn cheek_muscles_cover_the_jaw_in_both_profiles() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    for rig in load_rigs(&dir).iter().filter(|r| r.id != "demo") {
        let pose = rig.sample_animation(0, rig.animations[0].duration * 0.5);
        for yaw in [-90., 90.] {
            let camera = Camera {
                yaw,
                pitch: 0.,
                zoom: 1.,
            };
            let frame = render(rig, &pose, camera, Layer::Muscles, None, [620; 2]);
            let bare = render(rig, &pose, camera, Layer::Skeleton, None, [620; 2]);
            let jaw = bare
                .owners
                .iter()
                .zip(frame.image.pixels())
                .filter(|&(&bone, _)| bone != usize::MAX && rig.bones[bone].id.starts_with("jaw"));
            let total = jaw.clone().count();
            let covered = jaw.filter(|(_, p)| p[0] > p[1].saturating_mul(2)).count();
            // У змеи передняя часть обеих ветвей с зубами остаётся открытой.
            let visible = if rig.id == "snake" {
                5 * covered >= total && 2 * covered < total
            } else {
                3 * covered >= 2 * total
            };
            assert!(total > 0 && visible, "{} {yaw} {covered}/{total}", rig.id);
        }
    }
}

#[test]
fn fantasy_orbits_are_recessed_and_teeth_are_bound_to_each_jaw() {
    for kind in ["dragon", "wyvern"] {
        let h = build_fantasy_head(kind);
        // У каждого отверстия один непрерывный участок затенённой стенки.
        let mut cavities = 0;
        let mut orbits = 0;
        let mut teeth = [0, 0];
        let mut first = 0;
        for strip in h
            .materials
            .chunk_by(|a, b| a == b || matches!((a, b), (Material::Cavity(_), Material::Cavity(_))))
        {
            let faces = &h.faces[first..first + strip.len()];
            first += strip.len();
            if strip[0] == Material::Solid(IVORY) {
                continue;
            }
            if strip[0] == Material::Solid(TOOTH) {
                for tooth in faces.chunk_by(|a, b| h.jaw[a[0]] == h.jaw[b[0]]) {
                    let owner = h.jaw[tooth[0][0]];
                    assert!(tooth.iter().flatten().all(|&j| h.jaw[j] == owner));
                    teeth[usize::from(owner)] += 1;
                }
                continue;
            }
            cavities += 1;
            assert!(faces.iter().flatten().all(|&j| !h.jaw[j]));
            assert!(matches!(strip[0], Material::Cavity([1., _, _])));
            assert!(matches!(
                strip.last(),
                Some(Material::Cavity([_, 0.25, 0.25]))
            ));
            let throat = &faces[faces.len() - 80..];
            let floor = throat
                .iter()
                .step_by(2)
                .fold(Vec3::default(), |sum, t| sum.add(h.points[t[1]]))
                .mul(1. / 40.);
            assert!(throat
                .iter()
                .step_by(2)
                .all(|t| h.points[t[1]].sub(floor).len() > 0.012));
            // Глубина от центра наклонённого края, а не от одной его вершины.
            let rim = faces[..80]
                .iter()
                .step_by(2)
                .fold(Vec3::default(), |sum, t| sum.add(h.points[t[0]]))
                .mul(1. / 40.);
            if floor.2.abs() < 0.2 {
                orbits += 1;
                assert!(
                    rim.0.abs() - floor.0.abs() > 0.13,
                    "{kind} {rim:?} {floor:?}"
                );
            }
        }
        assert_eq!((cavities, orbits, teeth), (6, 2, [22, 22]));
    }
}

#[test]
fn head_parts_and_muscle_attachments_follow_the_rig() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    let rigs = load_rigs(&dir);
    for id in ["horse", "dog", "dragon", "wyvern", "snake"] {
        let rig = rigs.iter().find(|r| r.id == id).unwrap();
        let head = rig.head_mesh.as_ref().unwrap();
        for face in &head.faces {
            let owner = head.vertices[face[0]].0;
            assert!(face.iter().all(|&j| head.vertices[j].0 == owner), "{id}");
        }
        for (i, b) in rig
            .bones
            .iter()
            .enumerate()
            .filter(|(_, b)| b.shape == Shape::Head)
        {
            assert!(
                head.vertices.iter().filter(|(k, _)| *k == i).count()
                    > if b.id.starts_with("quadrate.") {
                        110
                    } else {
                        900
                    },
                "{id} {}",
                b.id
            );
        }
        for m in &rig.muscles {
            if let Some((other, _)) = &m.insertion {
                assert!(rig.bone_index(other).is_some(), "{id} {other}");
            }
        }
        for (i, clip) in rig.animations.iter().enumerate() {
            let pose = rig.sample_animation(i, clip.duration * 0.5);
            let world = world_transforms(rig, &pose);
            let (tris, split) = build_mesh(rig, &world);
            assert!(split > head.faces.len() && tris.len() > split);
            assert!(tris.iter().all(|t| t.p.iter().all(|p| p.len().is_finite())));
            for (j, b) in rig.bones.iter().enumerate() {
                if let Some((other, offset)) = &b.insertion {
                    let end = xf_point(world[rig.bone_index(other).unwrap()], (*offset).into());
                    let last = tris[..split].iter().rfind(|t| t.bone == j).unwrap();
                    assert!(last.p[1].sub(end).len() <= b.radius, "{id} {}", b.id);
                }
            }
            let mut cursor = split;
            for m in &rig.muscles {
                assert!(rig.bone_index(&m.bone).is_some());
                let count = if m.sections.is_empty() {
                    8 * 14 * 2
                } else {
                    assert!(m.sections.len() >= 2);
                    for (step, (bone, offset, w, h)) in m.sections.iter().enumerate().skip(1) {
                        let k = rig.bone_index(bone).unwrap();
                        assert!(*w > 0. && *h > 0.);
                        let first = cursor + (step - 1) * 32;
                        let center = tris[first].p[1].add(tris[first + 16].p[1]).mul(0.5);
                        assert!(center.sub(xf_point(world[k], (*offset).into())).len() < 1e-5);
                        assert_eq!(tris[first].bone, k);
                    }
                    (m.sections.len() - 1) * 16 * 2
                };
                if let Some((other, offset)) = &m.insertion {
                    let end = xf_point(world[rig.bone_index(other).unwrap()], (*offset).into());
                    let endpoint = tris[cursor + count - 1].p[1];
                    assert!(
                        endpoint.sub(end).len() < m.radii[0].max(m.radii[2]) * 0.05,
                        "{id} {}",
                        m.name
                    );
                }
                cursor += count;
            }
        }
    }
}
