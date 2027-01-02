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
    /// Цвет каждой грани: кость, тёмные глазницы/ноздри у дракона и виверны.
    pub(super) colors: Vec<[f32; 3]>,
}

impl Head {
    pub(super) fn bind(&self, rig: &Rig, models: &Path) -> anyhow::Result<HeadMesh> {
        let index = |id: &str| {
            rig.bone_index(id)
                .ok_or_else(|| anyhow::anyhow!("нет кости {id}"))
        };
        let skull = index("skull")?;
        type HeadParts = (Vec<[f32; 3]>, Vec<[usize; 3]>, Vec<[f32; 3]>, Vec<usize>);
        let (points, faces, colors, owners): HeadParts =
            if matches!(self.model.as_str(), "dragon" | "wyvern") {
                let built = build_fantasy_head(&self.model);
                let owners = built
                    .jaw
                    .iter()
                    .map(|&jaw| if jaw { index("jaw") } else { Ok(skull) })
                    .collect::<anyhow::Result<Vec<_>>>()?;
                let points = built.points.into_iter().map(|p| [p.0, p.1, p.2]).collect();
                (points, built.faces, built.colors, owners)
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
                let colors = vec![IVORY; faces.len()];
                (points, faces, colors, owners)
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
            colors,
        })
    }
}

const TOOTH: [f32; 3] = [0.99, 0.94, 0.82];

struct FantasyHead {
    points: Vec<Vec3>,
    jaw: Vec<bool>,
    faces: Vec<[usize; 3]>,
    colors: Vec<[f32; 3]>,
}

impl FantasyHead {
    fn add_grid(&mut self, rings: &[Vec<Vec3>], color: [f32; 3], jaw: bool) {
        let Some(sides) = rings.first().map(Vec::len) else {
            return;
        };
        let base = self.points.len();
        for ring in rings {
            for &p in ring {
                self.points.push(p);
                self.jaw.push(jaw);
            }
        }
        for r in 0..rings.len().saturating_sub(1) {
            for j in 0..sides {
                let k = (j + 1) % sides;
                let a = base + r * sides + j;
                let b = base + r * sides + k;
                let c = base + (r + 1) * sides + j;
                let d = base + (r + 1) * sides + k;
                if rings[r][j].sub(rings[r][k]).len() > 1e-7
                    || rings[r + 1][j].sub(rings[r + 1][k]).len() > 1e-7
                {
                    self.faces.push([a, c, b]);
                    self.colors.push(color);
                    self.faces.push([b, c, d]);
                    self.colors.push(color);
                }
            }
        }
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
        let rings: Vec<Vec<Vec3>> = sections
            .iter()
            .map(|&(z, cy, rx, ry)| {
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

    // Сечения от наружной стенки через костный валик до узкого канала.
    // Дно смещено к затылку. Кромка и стенка делят вершины и нормали.
    fn socket(&mut self, center: Vec3, normal: Vec3, width: f32, height: f32, slope: f32) {
        let u = Vec3(-normal.2, 0., normal.0).norm();
        let v = u.cross(normal).norm();
        let orbit = height > 0.1;
        let profile = [
            (1.32, -0.82, 1.),
            (1.22, -0.17, 1.),
            (1.13, 0.07, 1.),
            (1.05, 0.13, 1.),
            (0.99, 0.09, 0.95),
            (0.96, 0., 0.88),
            (0.955, -0.16, 0.77),
            (0.91, -0.37, 0.69),
            (0.81, -0.57, 0.62),
            (0.67, -0.75, 0.56),
            (0.48, -0.88, 0.50),
            (0.32, -0.93, 0.52),
            (0.24, -0.90, 0.62),
            (0.19, -0.94, 0.4),
            (0.16, -1.06, 0.26),
            (0., -1.12, 0.18),
        ];
        let rings: Vec<Vec<_>> = profile
            .iter()
            .map(|&(scale, depth, _)| {
                (0..40)
                    .map(|j| {
                        let angle = std::f32::consts::TAU * j as f32 / 40.;
                        let (s, c) = angle.sin_cos();
                        let a = c * normal.0.signum();
                        let taper = 1. - scale;
                        let uneven = 1. + 0.045 * (3. * angle).sin() - 0.034 * (4. * angle).cos();
                        let rim = scale * (0.1 * s - 0.18 * a * a);
                        center
                            .add(u.mul(
                                width * (scale * c * uneven - 0.29 * taper * normal.0.signum()),
                            ))
                            .add(v.mul(
                                height * (scale * (s * (1. - 0.19 * a) - slope * a) - 0.16 * taper),
                            ))
                            .add(normal.mul(
                                height * (depth + rim + 0.11 * taper * scale * (6. * angle).sin()),
                            ))
                    })
                    .collect()
            })
            .collect();
        let start = self.colors.len();
        self.add_grid(&rings, IVORY, false);
        for (band, strip) in self.colors[start..].chunks_mut(80).enumerate() {
            let shade = profile[band].2;
            strip.fill(IVORY.map(|v| v * if orbit { shade } else { shade * shade }));
        }
    }

    // Ветви челюсти с открытым пространством под нёбом.
    fn ramus(&mut self, side: f32, width: f32, reach: f32) {
        let rings: Vec<Vec<Vec3>> = [
            (-0.54, 0.25, -0.15, 0., 0.),
            (-0.49, 0.27, -0.16, 0.059, 0.068),
            (-0.38, 0.32, -0.21, 0.073, 0.123),
            (-0.24, 0.34, -0.24, 0.077, 0.153),
            (-0.1, 0.332, -0.275, 0.065, 0.12),
            (0.05, 0.312, -0.303, 0.056, 0.093),
            (0.22, 0.28, -0.315, 0.058, 0.084),
            (0.45, 0.233, -0.344, 0.061, 0.072),
            (0.63, 0.204, -0.36, 0.057, 0.073),
            (0.81, 0.165, -0.377, 0.061, 0.084),
            (0.93, 0.097, -0.38, 0.084, 0.09),
            (0.98, 0.04, -0.372, 0.079, 0.072),
            (1., 0., -0.364, 0.045, 0.033),
            (1.012, 0., -0.36, 0., 0.),
        ]
        .into_iter()
        .map(|(z, x, y, w, h)| {
            (0..16)
                .map(|j| {
                    let (s, c) = (std::f32::consts::TAU * j as f32 / 16.).sin_cos();
                    Vec3((x * side + w * c) * width, y + h * s, z * reach)
                })
                .collect()
        })
        .collect();
        self.add_grid(&rings, IVORY, true);
    }
}

fn build_fantasy_head(kind: &str) -> FantasyHead {
    let wyvern = kind == "wyvern";
    let mut h = FantasyHead {
        points: Vec::new(),
        jaw: Vec::new(),
        faces: Vec::new(),
        colors: Vec::new(),
    };
    let (width, reach) = if wyvern { (0.83, 1.08) } else { (1.08, 0.94) };
    // От затылочных мыщелков через височное сужение к парным
    // предчелюстным костям. Ширина носа растёт у корней клыков.
    let sections = [
        (-0.93, 0.005, 0., 0.),
        (-0.89, 0.02, 0.19, 0.145),
        (-0.79, 0.045, 0.32, 0.24),
        (-0.64, 0.089, 0.394, 0.296),
        (-0.48, 0.11, 0.408, 0.322),
        (-0.34, 0.126, 0.365, 0.32),
        (-0.21, 0.137, 0.238, 0.30),
        (-0.08, 0.144, 0.142, 0.265),
        (0.08, 0.113, 0.13, 0.246),
        (0.23, 0.075, 0.184, 0.224),
        (0.34, 0.063, 0.131, 0.207),
        (0.50, 0.04, 0.105, 0.189),
        (0.64, 0.021, 0.115, 0.176),
        (0.75, 0.007, 0.186, 0.171),
        (0.88, -0.003, 0.151, 0.167),
        (0.97, -0.038, 0.132, 0.139),
        (1.024, -0.066, 0.124, 0.103),
        (1.048, -0.074, 0.06, 0.063),
        (1.052, -0.075, 0., 0.),
    ]
    .map(|(z, y, w, h)| (z * if z > 0. { reach } else { 1. }, y, w * width, h));
    h.loft_z(&sections, 32, IVORY, false);
    for side in [-1., 1.] {
        let x = side * width;
        let p = |a, b, c| Vec3(x * a, b, c);
        h.ellipsoid(
            p(0.12, -0.062, -0.815),
            Vec3(0.106, 0.11, 0.112),
            14,
            10,
            IVORY,
            false,
        );
        // Височная и скуловая дуги охватывают орбиту, сзади остаётся окно.
        h.tube(
            &[
                p(0.28, -0.07, -0.58),
                p(0.382, -0.089, -0.42),
                p(0.431, -0.105, -0.26),
                p(0.436, -0.105, -0.094),
                p(0.406, -0.089, 0.083),
                p(0.345, -0.056, 0.235),
                p(0.271, -0.051, 0.368),
            ],
            &[0.072, 0.066, 0.042, 0.029, 0.032, 0.042, 0.051],
            14,
            IVORY,
            false,
        );
        h.socket(
            p(0.415, 0.143, -0.02),
            Vec3(side, 0.12, 0.20).norm(),
            if wyvern { 0.227 } else { 0.202 },
            if wyvern { 0.19 } else { 0.172 },
            0.22,
        );
        h.tube(
            &[
                p(0.233, 0.111, 0.293),
                p(0.321, 0.227, 0.166),
                p(0.376, 0.301, 0.028),
                p(0.405, 0.357, -0.144),
                p(0.346, 0.351, -0.347),
                p(0.231, 0.24, -0.542),
            ],
            &[0.029, 0.042, 0.049, 0.063, 0.089, 0.067],
            16,
            IVORY,
            false,
        );
        // Передний край верхней челюсти и альвеолярный гребень.
        h.tube(
            &[
                p(0.327, -0.052, 0.106),
                p(0.296, -0.081, 0.261 * reach),
                p(0.256, -0.094, 0.418 * reach),
                p(0.214, -0.111, 0.625 * reach),
                p(0.206, -0.125, 0.785 * reach),
                p(0.167, -0.126, 0.923 * reach),
                p(0.09, -0.128, 0.99 * reach),
                p(0., -0.124, 1.012 * reach),
            ],
            &[0.048, 0.067, 0.064, 0.056, 0.065, 0.061, 0.061, 0.051],
            14,
            IVORY,
            false,
        );
        h.socket(
            p(0.198, 0.09, 0.946 * reach),
            Vec3(side * 0.68, 0.58, 0.62).norm(),
            0.102,
            0.066,
            0.18,
        );
        h.tube(
            &[
                p(0.1, 0.294, -0.23),
                p(0.16, 0.31, 0.025),
                p(0.185, 0.236, 0.24),
                p(0.15, 0.169, 0.41 * reach),
                p(0.096, 0.162, 0.683 * reach),
                p(0.046, 0.112, 0.941 * reach),
            ],
            &[0.07, 0.071, 0.063, 0.04, 0.043, 0.032],
            12,
            IVORY,
            false,
        );
        // У дракона широкие загнутые щёчные шипы. У виверны
        // височный отросток продолжается назад вдоль гребня.
        let tip = if wyvern {
            p(0.57, 0.24, -1.13)
        } else {
            p(0.702, -0.07, -0.864)
        };
        h.tube(
            &[
                p(0.287, 0.013, -0.352),
                p(0.405, 0.009, -0.481),
                p(0.496, 0.022, -0.61),
                tip,
            ],
            &[0.114, 0.094, 0.065, 0.],
            14,
            IVORY,
            false,
        );
        // Парные нёбные пластинки с продольными краями хоан.
        h.tube(
            &[
                p(0.077, -0.115, -0.35),
                p(0.129, -0.135, -0.11),
                p(0.15, -0.134, 0.18),
                p(0.127, -0.136, 0.42 * reach),
                p(0.081, -0.148, 0.69 * reach),
                p(0.038, -0.151, 0.96 * reach),
            ],
            &[0.036, 0.03, 0.043, 0.041, 0.047, 0.031],
            12,
            IVORY,
            false,
        );
        // Нижняя граница предглазничного окна, слёзная кость и шов носовой кости.
        h.tube(
            &[
                p(0.351, -0.074, 0.178),
                p(0.308, 0.028, 0.213),
                p(0.271, 0.138, 0.248),
                p(0.199, 0.235, 0.265),
                p(0.122, 0.292, 0.157),
            ],
            &[0.054, 0.047, 0.032, 0.036, 0.019],
            14,
            IVORY,
            false,
        );
        h.tube(
            &[
                p(0.147, 0.269, 0.191),
                p(0.194, 0.192, 0.366 * reach),
                p(0.176, 0.153, 0.535 * reach),
                p(0.14, 0.102, 0.731 * reach),
                p(0.182, -0.042, 0.804 * reach),
            ],
            &[0.044, 0.038, 0.027, 0.036, 0.051],
            14,
            IVORY,
            false,
        );
        h.socket(
            p(0.217, 0.054, 0.471 * reach),
            Vec3(side, 0.04, 0.12).norm(),
            0.192 * reach,
            0.079,
            0.29,
        );
        // Задняя стенка орбиты, височный мост и затылочная линия.
        h.tube(
            &[
                p(0.42, -0.102, -0.203),
                p(0.439, 0.014, -0.245),
                p(0.411, 0.206, -0.271),
                p(0.341, 0.359, -0.32),
            ],
            &[0.056, 0.039, 0.045, 0.069],
            14,
            IVORY,
            false,
        );
        h.tube(
            &[
                p(0.396, 0.077, -0.408),
                p(0.418, 0.16, -0.581),
                p(0.33, 0.229, -0.731),
                p(0.177, 0.31, -0.718),
                p(0.019, 0.395, -0.595),
            ],
            &[0.062, 0.043, 0.055, 0.042, 0.021],
            14,
            IVORY,
            false,
        );
        h.tube(
            &[
                p(0.26, -0.133, -0.599),
                p(0.304, 0.016, -0.739),
                p(0.204, 0.17, -0.842),
                p(0.078, 0.228, -0.821),
            ],
            &[0.044, 0.049, 0.034, 0.014],
            12,
            IVORY,
            false,
        );
        h.tube(
            &[
                p(0.31, -0.344, -0.332),
                p(0.354, -0.358, -0.198),
                p(0.36, -0.346, 0.009),
                p(0.329, -0.34, 0.182 * reach),
                p(0.28, -0.376, 0.47 * reach),
            ],
            &[0.041, 0.052, 0.035, 0.022, 0.009],
            12,
            IVORY,
            true,
        );
        h.ramus(side, width, reach);
        h.ellipsoid(
            p(0.274, -0.155, -0.456),
            Vec3(0.084, 0.083, 0.085),
            18,
            10,
            IVORY,
            true,
        );
        h.tube(
            &[
                p(0.31, -0.292, -0.238),
                p(0.334, -0.164, -0.271),
                p(0.325, -0.037, -0.341),
                p(0.294, 0.043, -0.41),
            ],
            &[0.08, 0.071, 0.048, 0.014],
            12,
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
            (0.778, 0.201, 0.148),
            (0.864, 0.19, 0.123),
            (0.928, 0.154, 0.109),
            (0.977, 0.099, 0.097),
            (1.003, 0.034, 0.087),
        ]
        .into_iter()
        .enumerate()
        {
            let base = -0.108 - 0.05 * z;
            let r = if i == 6 { 0.038 } else { 0.028 };
            // Альвеола заглублена в край челюсти, коронка выходит из её воротника.
            h.tube(
                &[
                    p(a * 0.98, base + 0.054, z * reach),
                    p(a, base + 0.009, z * reach),
                    p(a, base - 0.014, z * reach),
                ],
                &[r * 1.42, r * 1.31, r * 1.12],
                10,
                IVORY,
                false,
            );
            h.cone(
                p(a, base, z * reach),
                p(a * 0.96, base - len, z * reach - 0.035),
                r,
                10,
                TOOTH,
                false,
            );
            let low = -0.227 - 0.093 * z;
            h.cone(
                p(a * 0.86, low, (z - 0.032) * reach),
                p(a * 0.82, low + 0.74 * len, (z - 0.059) * reach),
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
            Vec3(0., -0.165, 0.2),
            Vec3(0., -0.161, 0.54 * reach),
            Vec3(0., -0.164, 0.94 * reach),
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

const IVORY: [f32; 3] = [0.96, 0.88, 0.72];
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
        let mut circle = [(0., 0.); 16];
        for (j, p) in circle[..sides].iter_mut().enumerate() {
            *p = (std::f32::consts::TAU * j as f32 / sides as f32).sin_cos();
        }
        let mut prev = [(Vec3::default(), Vec3::default()); 16];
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
                            c: color,
                            bone: owner,
                            fibers: (muscle && self.color != TENDON).then_some(uv),
                        });
                    }
                }
            }
            prev = ring;
        }
    }

    fn bone(&mut self, xf: Xf, bone: &Bone, insertion: Option<Vec3>) {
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
            let sections = std::array::from_fn::<_, 29, _>(|i| {
                let t = i as f32 / 28.;
                let ridge = if i < 20 && i % 3 == 1 { 0.095 } else { 0. };
                let w = r * (1. - t).powf(0.74) * (1.26 + ridge);
                (
                    Vec3(0., l * t, -r * 2.1 * t * (1. - t)),
                    w,
                    w * (1.12 - t * 0.2),
                )
            });
            self.sweep(xf, &sections, 16, false);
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
        // Продольные профили в долях длины и радиуса. У лопатки и таза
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
                [-0.08, 0., 0., 0.],
                [0.04, 1., 1.28, 0.],
                [0.22, 0.73, 1.05, 0.],
                [0.51, 0.56, 0.84, 0.12],
                [0.78, 0.76, 1.13, 0.38],
                [0.93, 1.04, 1.31, 0.52],
                [1.04, 0.77, 0.83, 0.56],
                [1.09, 0., 0., 0.54],
            ],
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
            Ilium => &[
                [-0.06, 0., 0., 0.],
                [0.035, 1.39, 1.46, 0.],
                [0.13, 1.96, 1.68, 0.04],
                [0.3, 1.54, 1.51, 0.],
                [0.47, 0.89, 1.08, 0.06],
                [0.68, 0.54, 0.8, 0.15],
                [0.81, 0.49, 0.91, 0.],
                [0.98, 0., 0., 0.],
            ],
            Sacrum => &[
                [0., 0., 0., 0.],
                [0.04, 1.95, 0.8, 0.],
                [0.38, 1.45, 0.74, 0.],
                [0.9, 0.55, 0.54, 0.],
                [1.04, 0., 0., 0.],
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
        let mut sections = [(Vec3::default(), 0., 0.); 10];
        for (out, &[t, w, h, d]) in sections.iter_mut().zip(profile) {
            *out = (Vec3(0., t * l, d * r), w.max(0.005) * r, h.max(0.005) * r);
        }
        let side = if bone.id.ends_with('L') { 1. } else { -1. };
        if bone.shape == Femur {
            // Вертел и диафиз латеральнее головки. Шейка сходит к оси колена.
            for (p, w, h) in sections.iter_mut().take(6) {
                p.0 = side * r * (1. - p.1 / l / 0.6).max(0.) * 0.85;
                *w *= 0.84;
                *h *= 0.84;
            }
        }
        if bone.shape == Ilium {
            for (p, _, _) in sections.iter_mut().take(profile.len()) {
                p.0 = -side * r * 0.65 * (p.1 / l).powi(2);
            }
        }
        self.sweep(xf, &sections[..profile.len()], 10, false);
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
            for j in 0..4 {
                let base = xf_mul(
                    xf,
                    rot_x(77.),
                    Vec3(0., l * (0.14 + 0.21 * j as f32), 0.4 * r),
                );
                let height = r * (1.54 - 0.18 * j as f32);
                self.sweep(
                    base,
                    &[
                        (Vec3::default(), r * 0.48, l * 0.15),
                        (Vec3(0., height * 0.74, 0.), r * 0.21, l * 0.09),
                        (Vec3(0., height, 0.), r * 0.16, l * 0.075),
                        (Vec3(0., height * 1.04, 0.), 0., 0.),
                    ],
                    7,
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
        .bone(world[i], bone, insertion);
        // Край вертлужной впадины открывается наружу вдоль поперечной
        // оси крестца. Центр совпадает с шарниром бедра, даже при взмахе.
        if bone.shape == Shape::Ilium {
            let side = if bone.id.ends_with('L') { 1. } else { -1. };
            let r = bone.radius;
            let cup = Xf {
                p: xf_point(world[i], Vec3(0., bone.length, 0.)),
                r: mat_mul(world[0].r, rot_z(-90. * side)),
            };
            let sections = [
                (-1.12, 0.),
                (-0.88, 0.79),
                (-0.55, 1.04),
                (-0.18, 1.14),
                (0.03, 1.06),
                (0.08, 0.91),
                (-0.12, 0.82),
                (-0.43, 0.72),
                (-0.68, 0.45),
                (-0.79, 0.),
            ]
            .map(|(x, w)| (Vec3(0., x * r, 0.), w * r, w * r * 0.94));
            Surface {
                tris: &mut tris,
                bone: i,
                color,
            }
            .sweep(cup, &sections, 16, false);
        }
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
                c: head.colors.get(fi).copied().unwrap_or(IVORY),
                bone,
                fibers: None,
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
            c: [0.59, 0.26, 0.19],
            bone: if j < 5 { arm } else { wrist },
            fibers: None,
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
                        c: [0.59, 0.26, 0.19],
                        bone,
                        fibers: None,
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
                for surface in layer.chunk_by(|a, b| a.bone == b.bone && a.c == b.c) {
                    let t = &surface[0];
                    let bone = &rig.bones[t.bone];
                    if bone.shape != Shape::Hoof && t.c != PAD {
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
        // В каждой воронке один непрерывный участок затенённой стенки.
        let mut cavities = 0;
        let mut orbits = 0;
        let mut teeth = [0, 0];
        let mut first = 0;
        for strip in h
            .colors
            .chunk_by(|a, b| (*a == IVORY) == (*b == IVORY) && (*a == TOOTH) == (*b == TOOTH))
        {
            let faces = &h.faces[first..first + strip.len()];
            first += strip.len();
            if strip[0] == IVORY {
                continue;
            }
            if strip[0] == TOOTH {
                for tooth in faces.chunk_by(|a, b| h.jaw[a[0]] == h.jaw[b[0]]) {
                    let owner = h.jaw[tooth[0][0]];
                    assert!(tooth.iter().flatten().all(|&j| h.jaw[j] == owner));
                    teeth[usize::from(owner)] += 1;
                }
                continue;
            }
            cavities += 1;
            assert!(faces.iter().flatten().all(|&j| !h.jaw[j]));
            assert!(strip[0][0] > 0.75 && strip.last().unwrap()[0] < 0.25);
            let floor = h.points[faces.last().unwrap()[2]];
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
