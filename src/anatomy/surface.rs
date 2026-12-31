//! Поверхности в локальных координатах костей. Ось Y идёт от сустава к суставу.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Shape {
    #[default]
    Long,
    Short,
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
}

impl Head {
    pub(super) fn bind(&self, rig: &Rig, models: &Path) -> anyhow::Result<HeadMesh> {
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
        let index = |id: &str| {
            rig.bone_index(id)
                .ok_or_else(|| anyhow::anyhow!("нет кости {id}"))
        };
        let skull = index("skull")?;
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
                for (seed, bone) in [(486, "jaw.L"), (81, "jaw.R")] {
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
        let rest = world_transforms(rig, &Pose::default());
        let basis = xf_mul(rest[skull], rot_x(self.tilt - 90.), self.center.into());
        let [w, h, l] = self.scale;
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
            // Каждая грань комплектных OBJ целиком принадлежит одной кости.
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
        })
    }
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
        if bone.curve.is_some() || insertion.is_some() {
            let [a, b] = bone.curve.unwrap_or([[0., l / 3., -r], [0., l * 0.67, -r]]);
            let end = insertion.unwrap_or(Vec3(0., l, 0.));
            let a = Vec3::from(a);
            let b = Vec3::from(b).add(end.sub(Vec3(0., l, 0.)));
            let sections = std::array::from_fn::<_, 7, _>(|i| {
                let t = i as f32 / 6.;
                let u = 1. - t;
                let p = a
                    .mul(3. * u * u * t)
                    .add(b.mul(3. * u * t * t))
                    .add(end.mul(t * t * t));
                (p, r * (1.15 - 0.32 * t), r * 0.78)
            });
            self.sweep(xf, &sections, 7, false);
            return;
        }
        // Продольные профили в долях длины и радиуса. У лопатки и таза
        // расширяется пластина, у трубчатой кости — суставные концы.
        let profile: &[[f32; 4]] = match bone.shape {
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
                [0., 0., 0.5, 0.],
                [0.03, 0.3, 2.1, 0.],
                [0.16, 0.37, 2.55, 0.15],
                [0.56, 0.42, 1.58, 0.22],
                [0.85, 0.53, 0.76, 0.],
                [0.96, 0.95, 1.05, 0.],
                [1.04, 0., 0., 0.],
            ],
            Ilium => &[
                [-0.06, 0., 0., 0.],
                [0.05, 1.55, 1.8, 0.],
                [0.32, 1.06, 1.59, 0.],
                [0.68, 0.54, 0.8, 0.15],
                [0.93, 0.96, 1.08, 0.],
                [1.08, 0., 0., 0.],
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
                [0.03, 0.89, 0.82, 0.],
                [0.32, 0.77, 0.83, -0.1],
                [0.66, 0.66, 0.7, 0.],
                [0.93, 0.85, 0.78, 0.],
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
                [0., 0.73, 1.5, 0.],
                [0.5, 0.52, 1.08, 0.],
                [0.95, 0.57, 0.88, 0.],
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
        let mut sections = [(Vec3::default(), 0., 0.); 9];
        for (out, &[t, w, h, d]) in sections.iter_mut().zip(profile) {
            *out = (Vec3(0., t * l, d * r), w.max(0.005) * r, h.max(0.005) * r);
        }
        self.sweep(xf, &sections[..profile.len()], 10, false);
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
            if height > 0. {
                let arch = xf_mul(xf, rot_x(-90.), Vec3(0., l * 0.52, -0.42 * r));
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
                let base = xf_mul(xf, rot_z(side * 73.), Vec3(0., l * 0.38, -0.39 * r));
                self.sweep(
                    base,
                    &[
                        (Vec3::default(), l * 0.32, r * 0.48),
                        (Vec3(0., r * span * 0.72, -r * 0.21), l * 0.27, r * 0.22),
                        (Vec3(0., r * span, -r * 0.33), l * 0.16, r * 0.08),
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
                        r * 0.4
                    } else {
                        -r * 0.4
                    },
                    0.,
                    0.,
                ),
            );
            self.sweep(
                ridge,
                &[
                    (Vec3(0., 0.04 * l, 0.), r * 0.1, r * 0.13),
                    (Vec3(0., 0.52 * l, 0.), r * 0.44, r * 0.19),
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
    }
    if let Some(head) = &rig.head_mesh {
        let points: Vec<_> = head
            .vertices
            .iter()
            .zip(&head.normals)
            .map(|(&(i, p), &n)| (xf_point(world[i], p), mat_vec(world[i].r, n)))
            .collect();
        for &face in &head.faces {
            let p = face.map(|i| points[i].0);
            let bone = head.vertices[face[0]].0;

            tris.push(Tri {
                p,
                n: face.map(|i| points[i].1),
                c: IVORY,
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
fn wing_membrane(tris: &mut Vec<Tri>, rig: &Rig, world: &[Xf], side: &str) -> Option<()> {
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
            let frame = render(rig, &pose, camera, Layer::Muscles, None, 620);
            let bare = render(rig, &pose, camera, Layer::Skeleton, None, 620);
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
                head.vertices.iter().filter(|(k, _)| *k == i).count() > 900,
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
