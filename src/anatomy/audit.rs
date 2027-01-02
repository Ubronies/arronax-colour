use super::*;
use surface::{is_pelvis, is_spur};

fn models() -> Vec<Rig> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/anatomy");
    let mut rigs = load_rigs(&dir);
    rigs.retain(|r| r.id != "demo");
    assert_eq!(rigs.len(), 5);
    rigs
}

#[test]
fn anatomical_landmarks_and_labels_match_the_pose() {
    for rig in models() {
        let w = world_transforms(&rig, &Pose::default());
        let index = |id: &str| rig.bone_index(id).unwrap();
        let pos = |id: &str| w[index(id)].p;
        let tip = |id: &str| xf_point(w[index(id)], Vec3(0., rig.bones[index(id)].length, 0.));
        let mut labels = std::collections::HashSet::new();
        let mut axes = std::collections::HashSet::new();
        for (i, b) in rig.bones.iter().enumerate() {
            assert!(
                !b.name.is_empty() && labels.insert(&b.name),
                "{} {}",
                rig.id,
                b.name
            );
            let rounded = |Vec3(x, y, z): Vec3| [x, y, z].map(|v| (v * 10000.).round() as i32);
            let mut axis = [rounded(w[i].p), rounded(tip(&b.id))];
            axis.sort();
            assert!(
                axes.insert((axis, b.curve.is_some())),
                "{} {}",
                rig.id,
                b.id
            );
            if let Some((_, side)) = b.id.split_once('.') {
                let left = side.split('.').next().unwrap().ends_with('L');
                assert!(
                    b.name.contains(if left { "(Л)" } else { "(П)" }),
                    "{} {}",
                    rig.id,
                    b.name
                );
                if rig.id != "snake" {
                    let x = (w[i].p.0 + tip(&b.id).0) * 0.5;
                    assert!(if left { x > 0. } else { x < 0. }, "{} {}", rig.id, b.id);
                }
            }
            if matches!(b.shape, Shape::Vertebra | Shape::Caudal | Shape::Head)
                && !b.id.starts_with("jaw")
                && !b.id.starts_with("quadrate")
            {
                if let Some(parent) = &b.parent {
                    let gap = w[i]
                        .p
                        .sub(if parent == "sacrum" && b.shape == Shape::Vertebra {
                            pos(parent)
                        } else {
                            tip(parent)
                        });
                    assert!(gap.len() < 0.0001, "{} {}", rig.id, b.id);
                }
            }
        }
        if rig.id == "snake" {
            // Начальные сечения хвостовых мышц должны пересекать
            // эллипс глубокой мышцы даже на тонком конце хвоста.
            let tail = rig
                .muscles
                .iter()
                .filter(|m| m.sections.first().is_some_and(|s| s.0 == "v0"));
            let core = &tail
                .clone()
                .find(|m| m.name.starts_with("Глубокая"))
                .unwrap()
                .sections;
            assert_eq!(tail.clone().count(), 4);
            for m in tail.filter(|m| !m.name.starts_with("Глубокая")) {
                let (_, [x, _, z], rx, rz) = m.sections[0];
                let (_, [_, _, cz], w, h) = core[0];
                assert!(
                    (x / (w + rx)).powi(2) + ((z - cz) / (h + rz)).powi(2) <= 1.,
                    "{}",
                    m.name
                );
            }
            for j in 0..150 {
                let n = rig
                    .bones
                    .iter()
                    .filter(|b| {
                        b.id.starts_with("rib") && b.parent.as_deref() == Some(&format!("v{j}"))
                    })
                    .count();
                assert_eq!(n, if (29..148).contains(&j) { 2 } else { 0 });
            }
            for side in ["L", "R"] {
                let jaw = format!("jaw.{side}");
                assert!(pos(&jaw).sub(tip(&format!("quadrate.{side}"))).len() < 0.0001);
                assert!(pos(&jaw).sub(pos("skull")).len() < 0.034);
            }
            continue;
        }
        for side in ["L", "R"] {
            let at = |s: &str| pos(&format!("{s}{side}"));
            let end = |s: &str| tip(&format!("{s}{side}"));
            let (femur, tibia, foot) = if rig.patagium {
                ("hind0.", "hind1.", "hind2.")
            } else {
                ("femur.H", "tibia.H", "cannon.H")
            };
            assert!(end("ilium.").sub(at(femur)).len() < 0.0001);
            assert!(at(tibia).2 > at(femur).2 && at(foot).2 < at(tibia).2);
            assert!(at(femur).1 > at(tibia).1 && at(tibia).1 > at(foot).1);
            if rig.patagium {
                assert!(end("girdle.").sub(at("wing.")).len() < 0.0001);
                let keel = w[index("keel")].local(end("coracoid."));
                assert!(
                    keel.0.hypot(keel.2) < 0.065
                        && (0.0..rig.bones[index("keel")].length).contains(&keel.1)
                );
                assert!(at("girdle.").2 < at("wing.").2 - 0.25);
            } else {
                assert!(at("scapula.F").2 < at("humerus.F").2);
                assert!(at("radius.F").2 < at("humerus.F").2);
                assert!(at("patella.").2 > at(tibia).2);
                if rig.id == "dog" {
                    assert!(tip(&format!("rib13.{side}.2")).2 > pos("L4").2);
                    for leg in ["F", "H"] {
                        let mut last = 0.;
                        for digit in 2..=5 {
                            let toe = at(&format!("toe{digit}.{leg}")).0.abs();
                            assert!(toe > last + 0.009);
                            last = toe;
                        }
                    }
                }
            }
        }
        if rig.id == "horse" {
            // Ориентиры боковой проекции в метрах. Стойка симметричная,
            // у референса правая и левая ноги стоят на разных отметках.
            for (id, y, z, tolerance) in [
                ("skull", 1.94, 1.12, 0.12),
                ("T1", 1.32, 0.69, 0.08),
                ("sternum", 0.93, 0.65, 0.05),
                ("rib8.L.2", 1.14, 0.25, 0.05),
                ("L1", 1.39, -0.23, 0.09),
                ("sacrum", 1.45, -0.45, 0.12),
                ("tail1", 1.38, -0.78, 0.13),
                ("humerus.FL", 1.1, 0.69, 0.09),
                ("radius.FL", 0.86, 0.50, 0.09),
                ("cannon.FL", 0.49, 0.50, 0.08),
                ("femur.HL", 1.23, -0.59, 0.09),
                ("tibia.HL", 0.94, -0.4, 0.11),
                ("cannon.HL", 0.51, -0.65, 0.10),
            ] {
                let p = pos(id);
                assert!((p.1 - y).hypot(p.2 - z) < tolerance, "{id} {p:?}");
            }
            assert!(
                rig.bones[index("radius.FL")].length > rig.bones[index("cannon.FL")].length * 1.35
            );
        }
    }
}

// Пересечение ребра с треугольником, включая узкую суставную щель.
// Проверяем отрисованные грани, а не только родство узлов в JSON.
fn contact([a, b, c]: [Vec3; 3], other: [Vec3; 3], gap: f32) -> Option<Vec3> {
    let n = b.sub(a).cross(c.sub(a));
    let tolerance = gap * n.len();
    if tolerance < 1e-12 {
        return None;
    }
    let signed = other.map(|p| p.sub(a).dot(n));
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (u, v) = (signed[i], signed[j]);
        if u.min(v) > tolerance || u.max(v) < -tolerance {
            continue;
        }
        let p = if u * v < 0. {
            other[i].add(other[j].sub(other[i]).mul(u / (u - v)))
        } else if u.abs() < v.abs() {
            other[i]
        } else {
            other[j]
        };
        if [(a, b), (b, c), (c, a)]
            .into_iter()
            .all(|(x, y)| y.sub(x).cross(p.sub(x)).dot(n) >= -tolerance * y.sub(x).len())
        {
            return Some(p);
        }
    }
    None
}

#[test]
fn skeleton_surfaces_form_connected_chains() {
    for rig in models() {
        let w = world_transforms(&rig, &Pose::default());
        let (tris, split) = build_mesh(&rig, &w);
        let gap = match rig.id.as_str() {
            "snake" => 0.0007,
            "dog" => 0.0015,
            "horse" => 0.003,
            _ => 0.004,
        };
        let mut faces = vec![Vec::new(); rig.bones.len()];
        for t in &tris[..split] {
            faces[t.bone].push(t.p);
        }
        let mut component: Vec<_> = (0..faces.len()).collect();
        let bounds: Vec<_> = faces
            .iter()
            .map(|mesh| {
                assert!(!mesh.is_empty());
                Bounds::of(mesh.iter().flatten().copied())
            })
            .collect();
        for (i, b) in rig.bones.iter().enumerate() {
            for j in 0..i {
                if component[i] == component[j] {
                    continue;
                }
                if !bounds[i].overlaps(bounds[j], gap) {
                    continue;
                }
                let touches = faces[i].iter().any(|&u| {
                    faces[j]
                        .iter()
                        .any(|&v| contact(u, v, gap).is_some() || contact(v, u, gap).is_some())
                });
                if touches {
                    let old = component[i];
                    let new = component[j];
                    for n in &mut component {
                        if *n == old {
                            *n = new;
                        }
                    }
                }
            }
            // Лопатка передней ноги подвешена на мышцах грудной клетки.
            // У питона тазовые рудименты тоже удерживаются мышцами.
            if b.id.starts_with("scapula.") || b.id.starts_with("pelvicSpur.") {
                let p = w[i].p;
                assert!(tris[split..]
                    .iter()
                    .filter(|t| t.bone != i)
                    .flat_map(|t| t.p)
                    .any(|v| v.sub(p).len() < b.radius * 2.));
                component[i] = component[0];
            }
        }
        let loose: Vec<_> = rig
            .bones
            .iter()
            .zip(&component)
            .filter(|(_, n)| **n != component[0])
            .map(|(b, _)| &b.id)
            .collect();
        assert!(loose.is_empty(), "{} {:?}", rig.id, loose);
    }
}

#[test]
fn rectangular_viewport_centers_the_model_and_picks_the_displayed_pixel() {
    for rig in models() {
        for [w, h] in [[894, 414], [694, 374], [834, 502], [360, 480]] {
            let frame = render(
                &rig,
                &Pose::default(),
                rig.camera(),
                Layer::Both,
                None,
                [w, h],
            );
            assert_eq!(frame.image.dimensions(), (w, h));
            let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
            for (x, y, p) in frame.image.enumerate_pixels() {
                if p.0 != [24, 26, 31, 255] {
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                    if (x + y) % 23 == 0 {
                        let owner = frame.owners[(y * w + x) as usize];
                        assert_ne!(owner, usize::MAX);
                        assert_eq!(
                            frame.pick_viewport(
                                (x as f32 + 0.5) / w as f32,
                                (y as f32 + 0.5) / h as f32,
                                [w, h]
                            ),
                            Some(owner)
                        );
                    }
                }
            }
            assert!(left < right && top < bottom);
            let mut filled = false;
            for (a, b, span) in [
                (left, w - 1 - right, right - left + 1),
                (top, h - 1 - bottom, bottom - top + 1),
            ] {
                let margin = 24. + 0.15 * span as f32;
                assert!(
                    a.min(b) as f32 >= margin - 2.,
                    "{} {w}×{h}: {a} {b} {margin}",
                    rig.id
                );
                assert!(a.abs_diff(b) <= 5, "{} {a} {b}", rig.id);
                filled |= a.max(b) as f32 <= margin + 5.;
            }
            assert!(filled, "{} {w}×{h}", rig.id);
        }
    }
}

#[test]
fn picking_while_resizing_excludes_the_bars_around_the_previous_frame() {
    let frame = Frame {
        image: image::RgbaImage::new(200, 100),
        owners: (0..20000).collect(),
    };
    assert_eq!(frame.pick_viewport(0.25, 0.375, [400, 400]), Some(5050));
    assert_eq!(frame.pick_viewport(0.25, 0.125, [400, 400]), None);
    assert_eq!(frame.pick_viewport(0.375, 0.25, [800, 200]), Some(5050));
    assert_eq!(frame.pick_viewport(0.125, 0.25, [800, 200]), None);
}
#[derive(Clone, Copy)]
struct Bounds(Vec3, Vec3);

impl Bounds {
    fn of(points: impl Iterator<Item = Vec3>) -> Self {
        let mut lo = Vec3(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut hi = lo.mul(-1.);
        for p in points {
            lo = Vec3(lo.0.min(p.0), lo.1.min(p.1), lo.2.min(p.2));
            hi = Vec3(hi.0.max(p.0), hi.1.max(p.1), hi.2.max(p.2));
        }
        Self(lo, hi)
    }
    fn overlaps(self, b: Self, g: f32) -> bool {
        let Self(a, c) = self;
        let Self(b, d) = b;
        a.0 <= d.0 + g
            && c.0 + g >= b.0
            && a.1 <= d.1 + g
            && c.1 + g >= b.1
            && a.2 <= d.2 + g
            && c.2 + g >= b.2
    }
}

#[test]
fn thorax_wings_and_pelvis_clear_unrelated_bones() {
    for mut rig in models() {
        rig.muscles.clear();
        // Близость плеча к рёбрам проверяем на самих гранях, включая
        // гребень лопатки, суставные концы и подвижный рёберный хрящ.
        let rib = |b: &Bone| matches!(b.shape, Shape::Rib | Shape::FreeRib | Shape::Cartilage);
        let axial = |b: &Bone| {
            matches!(
                b.shape,
                Shape::Vertebra | Shape::Caudal | Shape::Sacrum | Shape::Spine
            )
        };
        let shoulder = |b: &Bone| {
            matches!(b.shape, Shape::Blade | Shape::Humerus)
                || b.id.starts_with("wing.")
                || b.id.starts_with("coracoid.")
        };
        let wing = |b: &Bone| {
            rig.patagium
                && (b.id.starts_with("digit")
                    || b.id.starts_with("radius.")
                    || b.id.starts_with("ulna.")
                    || b.id.starts_with("wing."))
        };
        let mut pairs = Vec::new();
        for (i, b) in rig.bones.iter().enumerate() {
            for (j, a) in rig.bones[..i].iter().enumerate() {
                if b.parent.as_ref() == Some(&a.id)
                    && b.shape != Shape::Femur
                    && !b.id.starts_with("pelvicSpur.")
                {
                    continue;
                }
                let check = |u: &Bone, v: &Bone| {
                    (rib(u)
                        && !matches!(v.shape, Shape::Sternum | Shape::Keel)
                        && !axial(v)
                        && !rib(v))
                        || (rib(u)
                            && rib(v)
                            && u.shape != Shape::Cartilage
                            && v.shape != Shape::Cartilage
                            && u.parent != v.parent)
                        || (rig.id == "snake" && rib(u) && axial(v))
                        || (is_pelvis(u)
                            && (axial(v)
                                || rib(v)
                                || (is_pelvis(v)
                                    && v.id.ends_with(".R")
                                    && u.id.ends_with(".L")
                                    && !v.id.starts_with("pubis.")
                                    && !v.id.starts_with("archPelvis.")
                                    && !v.id.starts_with("ramus."))))
                        || (shoulder(u)
                            && (axial(v) || is_pelvis(v) || (shoulder(v) && v.parent != u.parent)))
                        || (wing(u)
                            && (is_pelvis(v)
                                || axial(v)
                                || v.id.starts_with("hind")
                                || v.id.starts_with("front")
                                || (wing(v) && u.id.ends_with(".L") && v.id.ends_with(".R"))))
                        || (is_spur(u) && axial(v))
                        || (u.id.starts_with("fang.") && v.id == "jaw")
                };
                if check(a, b)
                    || check(b, a)
                    || (a.shape == Shape::Femur && is_pelvis(b))
                    || (b.shape == Shape::Femur && is_pelvis(a))
                {
                    pairs.push((i, j));
                }
            }
        }
        assert!(!pairs.is_empty());
        for phase in 0..=rig.animations.len() * 32 {
            let pose = if phase == 0 {
                Pose::default()
            } else {
                let i = (phase - 1) / 32;
                rig.sample_animation(
                    i,
                    rig.animations[i].duration * ((phase - 1) % 32) as f32 / 32.,
                )
            };
            let w = world_transforms(&rig, &pose);
            let (mesh, split) = build_mesh(&rig, &w);
            let mut faces = vec![Vec::new(); rig.bones.len()];
            for t in &mesh[..split] {
                faces[t.bone].push((Bounds::of(t.p.into_iter()), t.p));
            }
            let bounds: Vec<_> = faces
                .iter()
                .map(|f| Bounds::of(f.iter().flat_map(|t| t.1)))
                .collect();
            let gap = 0.00002;
            for &(i, j) in &pairs {
                if !bounds[i].overlaps(bounds[j], gap) {
                    continue;
                }
                let (a, b) = (&rig.bones[i], &rig.bones[j]);
                // В контакте с тазом допускается только головка бедра в пределах чаши.
                let hip = (is_pelvis(a) || is_pelvis(b))
                    .then(|| {
                        [i, j]
                            .into_iter()
                            .find(|&k| rig.bones[k].shape == Shape::Femur)
                    })
                    .flatten();
                let in_joint = |point: Vec3| {
                    hip.is_some_and(|k| point.sub(w[k].p).len() <= rig.bones[k].radius * 1.35)
                };
                let intersects = faces[i].iter().any(|&(u, p)| {
                    // Если вся грань в пределах сустава, её пересечения
                    // с чашей также лежат внутри допустимой сферы.
                    if p.into_iter().all(in_joint) {
                        return false;
                    }
                    faces[j].iter().any(|&(v, q)| {
                        if !u.overlaps(v, gap) {
                            return false;
                        }
                        [contact(p, q, gap), contact(q, p, gap)]
                            .into_iter()
                            .flatten()
                            .any(|point| !in_joint(point))
                    })
                });
                assert!(!intersects, "{} {phase} {} {}", rig.id, a.id, b.id);
            }
        }
    }
}

#[test]
fn pelvic_ring_and_hip_pivots_follow_the_sacrum() {
    for rig in models() {
        if rig.id == "snake" {
            assert!(rig
                .bones
                .iter()
                .all(|b| !is_pelvis(b) && !matches!(b.shape, Shape::Sacrum | Shape::Femur)));
            for side in ["L", "R"] {
                let id = format!("pelvicSpur.{side}");
                let spur = rig.bone_index(&id).unwrap();
                assert_eq!(rig.bones[spur].parent.as_deref(), Some("v28"));
                assert!(rig
                    .muscles
                    .iter()
                    .any(|m| m.sections.iter().any(|s| s.0 == id)));
                for prefix in ["iliacSpur", "ischialSpur", "femoralSpur", "spur"] {
                    assert!(rig.bone_index(&format!("{prefix}.{side}")).is_some());
                }
            }
            for n in 1..150 {
                let b = &rig.bones[rig.bone_index(&format!("v{n}")).unwrap()];
                assert_eq!(b.parent.as_deref(), Some(format!("v{}", n - 1).as_str()));
            }
            continue;
        }
        let rest = world_transforms(&rig, &Pose::default());
        let index = |id: &str| rig.bone_index(id).unwrap();
        let sacrum = index("sacrum");
        let joint = index("symphysis");
        for (i, clip) in rig.animations.iter().enumerate() {
            for k in 0..32 {
                let w = world_transforms(
                    &rig,
                    &rig.sample_animation(i, clip.duration * k as f32 / 32.),
                );
                let tip = |i: usize| xf_point(w[i], Vec3(0., rig.bones[i].length, 0.));
                for (j, b) in rig.bones.iter().enumerate().filter(|(_, b)| is_pelvis(b)) {
                    let relative = |world: &[Xf]| mat_mul(transpose(world[sacrum].r), world[j].r);
                    let rotation = relative(&w);
                    let neutral = relative(&rest);
                    assert!(
                        w[sacrum]
                            .local(w[j].p)
                            .sub(rest[sacrum].local(rest[j].p))
                            .len()
                            < 1e-5
                            && rotation
                                .iter()
                                .flatten()
                                .zip(neutral.iter().flatten())
                                .all(|(a, b)| (a - b).abs() < 1e-5),
                        "{} {}",
                        rig.id,
                        b.id
                    );
                }
                for side in ["L", "R"] {
                    let at = |s: &str| index(&format!("{s}{side}"));
                    let il = at("ilium.");
                    let seat = at("ischium.");
                    let pubis = at("pubis.");
                    let arc = at(if rig.patagium {
                        "ramus."
                    } else {
                        "archPelvis."
                    });
                    let leg = at(if rig.patagium { "hind0." } else { "femur.H" });
                    for (child, parent) in [
                        (il, sacrum),
                        (leg, il),
                        (seat, il),
                        (pubis, il),
                        (arc, seat),
                    ] {
                        assert_eq!(
                            rig.bones[child].parent.as_ref(),
                            Some(&rig.bones[parent].id)
                        );
                    }
                    assert!(w[sacrum].local(w[il].p).0.abs() > rig.bones[sacrum].radius);
                    assert!(tip(il).sub(w[leg].p).len() < 1e-5);
                    assert!(
                        tip(pubis).sub(w[joint].p).len() < 1e-5
                            && tip(arc).sub(tip(joint)).len() < 1e-5
                    );
                    assert!(tip(seat).2 < tip(joint).2 && tip(joint).2 < w[joint].p.2);
                    assert!(w[joint].p.1 < tip(il).1 && tip(il).1 < w[il].p.1);
                }
            }
        }
    }
}

#[test]
fn acetabulum_leaves_room_for_the_entire_femoral_head() {
    for rig in models().into_iter().filter(|r| r.id != "snake") {
        let w = world_transforms(&rig, &Pose::default());
        let (mesh, split) = build_mesh(&rig, &w);
        let pelvis: Vec<_> = mesh[..split]
            .iter()
            .filter(|t| is_pelvis(&rig.bones[t.bone]))
            .collect();
        for side in ["L", "R"] {
            let at = |prefix: &str| rig.bone_index(&format!("{prefix}{side}")).unwrap();
            let leg = at(if rig.patagium { "hind0." } else { "femur.H" });
            let hip = w[leg].p;
            let sphere = rig.bones[leg].radius * 0.8;
            // Проверяем ближайшую точку каждой грани, включая её рёбра.
            for t in &pelvis {
                let [a, b, c] = t.p.map(|p| p.sub(hip));
                let normal = b.sub(a).cross(c.sub(a));
                let mut inside = normal.dot(normal) > 0.;
                for (u, v) in [(a, b), (b, c), (c, a)] {
                    let edge = v.sub(u);
                    inside &= u.cross(v).dot(normal) >= 0.;
                    let scale =
                        (-u.dot(edge) / edge.dot(edge).max(f32::EPSILON.powi(2))).clamp(0., 1.);
                    assert!(
                        u.add(edge.mul(scale)).len() > sphere,
                        "{} {}",
                        rig.id,
                        rig.bones[t.bone].id
                    );
                }
                if inside {
                    assert!(
                        a.dot(normal).abs() > sphere * normal.len(),
                        "{} {}",
                        rig.id,
                        rig.bones[t.bone].id
                    );
                }
            }
            // У вырезки чаша глубже сферы. Ветви могут касаться внешней
            // стенки, но не должны выходить на затенённую суставную поверхность.
            let il = at("ilium.");
            let lining: Vec<_> = pelvis
                .iter()
                .copied()
                .filter(|t| t.bone == il && matches!(t.material, Material::Cavity(_)))
                .collect();
            assert!(!lining.is_empty());
            for other in [at("ischium."), at("pubis.")] {
                let branch: Vec<_> = pelvis.iter().copied().filter(|t| t.bone == other).collect();
                assert!(
                    contacts(&lining, &branch).is_empty(),
                    "{} {}",
                    rig.id,
                    rig.bones[other].id
                );
            }
        }
    }
}

#[test]
fn pelvic_branches_join_around_an_open_obturator_foramen() {
    for rig in models().into_iter().filter(|r| r.id != "snake") {
        let w = world_transforms(&rig, &Pose::default());
        let (mesh, split) = build_mesh(&rig, &w);
        let pelvis: Vec<_> = mesh[..split]
            .iter()
            .filter(|t| is_pelvis(&rig.bones[t.bone]))
            .collect();
        let sacrum = w[rig.bone_index("sacrum").unwrap()];
        for side in ["L", "R"] {
            let at = |prefix: &str| rig.bone_index(&format!("{prefix}{side}")).unwrap();
            let r = rig.bones[at("ilium.")].radius;
            let faces = |k: usize| {
                mesh[..split]
                    .iter()
                    .filter(|t| t.bone == k)
                    .collect::<Vec<_>>()
            };
            let arc = at(if rig.patagium {
                "ramus."
            } else {
                "archPelvis."
            });
            let il = at("ilium.");
            let ischium = at("ischium.");
            let pubis = at("pubis.");
            let joint = rig.bone_index("symphysis").unwrap();
            for (a, b) in [
                (il, rig.bone_index("sacrum").unwrap()),
                (il, ischium),
                (il, pubis),
                (ischium, arc),
                (arc, joint),
                (pubis, joint),
            ] {
                assert!(
                    !contacts(&faces(a), &faces(b)).is_empty(),
                    "{} {} {}",
                    rig.id,
                    rig.bones[a].id,
                    rig.bones[b].id
                );
            }
            let mid = |i: usize| xf_point(w[i], Vec3(0., 0.5 * rig.bones[i].length, 0.));
            let center = mid(pubis).add(mid(arc)).mul(0.5);
            let across = mat_vec(sacrum.r, Vec3(r * 0.36, 0., 0.));
            let along = mat_vec(sacrum.r, Vec3(0., r * 0.56, 0.));
            let height = mat_vec(sacrum.r, Vec3(0., 0., r * 1.15));
            // Девять лучей через окно между реальными ветвями тазового кольца.
            for i in -1..=1 {
                for j in -1..=1 {
                    let p = center.add(across.mul(i as f32)).add(along.mul(j as f32));
                    for t in &pelvis {
                        assert!(
                            contact(t.p, [p.sub(height), p, p.add(height)], 0.00002).is_none(),
                            "{} {side} {} {i} {j}",
                            rig.id,
                            rig.bones[t.bone].id
                        );
                    }
                }
            }
        }
    }
}

fn contacts(a: &[&Tri], b: &[&Tri]) -> Vec<Vec3> {
    let gap = 0.00002;
    let bounds = |group: &[&Tri]| Bounds::of(group.iter().flat_map(|t| t.p));
    let mut hits = Vec::new();
    let groups: Vec<_> = b.chunks(32).map(|g| (bounds(g), g)).collect();
    for u in a.chunks(32) {
        let bb = bounds(u);
        for &(other, v) in &groups {
            if !bb.overlaps(other, gap) {
                continue;
            }
            for p in u {
                let one = Bounds::of(p.p.into_iter());
                if !one.overlaps(other, gap) {
                    continue;
                }
                for q in v {
                    if one.overlaps(Bounds::of(q.p.into_iter()), gap) {
                        if let Some(point) =
                            contact(p.p, q.p, gap).or_else(|| contact(q.p, p.p, gap))
                        {
                            hits.push(point);
                        }
                    }
                }
            }
        }
    }
    hits
}

#[test]
fn cavity_shading_is_continuous_across_shared_vertices() {
    for rig in models().iter().filter(|r| r.id != "snake") {
        let (mesh, split) = build_mesh(rig, &world_transforms(rig, &Pose::default()));
        let mut seen = std::collections::HashMap::new();
        let mut surfaces = std::collections::HashSet::new();
        for t in &mesh[..split] {
            let Material::Cavity(shade) = t.material else {
                continue;
            };
            assert!(shade[0] != shade[1] || shade[1] != shade[2]);
            surfaces.insert(t.bone);
            for (Vec3(x, y, z), value) in t.p.into_iter().zip(shade) {
                let key = [x, y, z].map(f32::to_bits);
                assert_eq!(*seen.entry(key).or_insert(value), value, "{}", rig.id);
            }
        }
        assert_eq!(
            surfaces.len(),
            if rig.patagium { 3 } else { 2 },
            "{}",
            rig.id
        );
    }
}

#[test]
fn fantasy_cheek_and_temporal_muscles_reach_both_bones() {
    for mut rig in models().into_iter().filter(|r| r.patagium) {
        rig.patagium = false;
        rig.muscles
            .retain(|m| m.bone == "skull" && m.sections.last().is_some_and(|s| s.0 == "jaw"));
        assert_eq!(rig.muscles.len(), 4);
        let jaw = rig.bone_index("jaw").unwrap();
        let skull = rig.bone_index("skull").unwrap();
        for angle in [0., 1.5, 3.] {
            let mut pose = Pose::for_rig(&rig);
            pose.rotations[jaw][0] = angle;
            let (mesh, split) = build_mesh(&rig, &world_transforms(&rig, &pose));
            for bone in [skull, jaw] {
                let faces: Vec<_> = mesh[..split].iter().filter(|t| t.bone == bone).collect();
                let mut strips = &mesh[split..];
                for m in &rig.muscles {
                    let (part, rest) = strips.split_at((m.sections.len() - 1) * 32);
                    let attachment: Vec<_> = part.iter().filter(|t| t.bone == bone).collect();
                    assert!(
                        !contacts(&faces, &attachment).is_empty(),
                        "{} {angle} {} {}",
                        rig.id,
                        m.name,
                        rig.bones[bone].id
                    );
                    strips = rest;
                }
                assert!(strips.is_empty());
            }
        }
    }
}

#[test]
fn lower_jaw_muscles_clear_the_skull_and_dentition() {
    for mut rig in models().into_iter().filter(|r| r.patagium) {
        // Изолируем мышцы, целиком привязанные к нижней челюсти.
        // У жевательной и височной мышц верхнее крепление на самом черепе.
        rig.muscles.retain(|m| m.bone == "jaw");
        rig.patagium = false;
        let jaw = rig.bone_index("jaw").unwrap();
        let skull = rig.bone_index("skull").unwrap();
        for angle in [0., 1.5, 3.] {
            let mut pose = Pose::for_rig(&rig);
            pose.rotations[jaw][0] = angle;
            let (mesh, split) = build_mesh(&rig, &world_transforms(&rig, &pose));
            let forbidden: Vec<_> = mesh[..split]
                .iter()
                .filter(|t| {
                    t.bone == skull
                        || t.material == Material::Solid(surface::TOOTH)
                        || rig.bones[t.bone].id.starts_with("fang.")
                })
                .collect();
            let muscles: Vec<_> = mesh[split..].iter().collect();
            let mandible: Vec<_> = mesh[..split].iter().filter(|t| t.bone == jaw).collect();
            assert!(
                !contacts(&mandible, &muscles).is_empty(),
                "{} {angle}",
                rig.id
            );
            assert!(
                contacts(&forbidden, &muscles).is_empty(),
                "{} {angle}",
                rig.id
            );
        }
    }
}

#[test]
fn fantasy_jaws_and_horns_clear_unrelated_surfaces() {
    for rig in models().into_iter().filter(|r| r.patagium) {
        let index = |id: &str| rig.bone_index(id).unwrap();
        let jaw = index("jaw");
        let skull = index("skull");
        for angle in [0., 1.5, 3.] {
            let mut pose = Pose::for_rig(&rig);
            pose.rotations[jaw][0] = angle;
            let w = world_transforms(&rig, &pose);
            let (mesh, split) = build_mesh(&rig, &w);
            let parts = |i: usize| {
                mesh[..split]
                    .iter()
                    .filter(|t| t.bone == i)
                    .collect::<Vec<_>>()
            };
            let upper = parts(skull);
            let lower = parts(jaw);
            let muscles: Vec<_> = mesh[split..]
                .iter()
                .filter(|t| {
                    t.bone == jaw || t.bone == skull || rig.bones[t.bone].id.starts_with("neck")
                })
                .collect();
            let walls: Vec<_> = upper
                .iter()
                .copied()
                .filter(|t| matches!(t.material, Material::Cavity(_)))
                .collect();
            let teeth: Vec<_> = upper
                .iter()
                .chain(&lower)
                .copied()
                .filter(|t| t.material == Material::Solid(surface::TOOTH))
                .collect();
            assert!(contacts(&teeth, &muscles).is_empty(), "{} {angle}", rig.id);
            let intrusion = contacts(&walls, &muscles);
            assert!(
                intrusion.is_empty(),
                "{} {angle} {:?}",
                rig.id,
                intrusion.first().map(|&p| w[skull].local(p))
            );
            let hits = contacts(&upper, &lower);
            // Контакт верхней и нижней челюсти допустим у мыщелков.
            assert!(
                !hits.is_empty()
                    && hits.iter().all(|&v| {
                        let p = w[jaw].local(v);
                        p.1.hypot(p.2) < 0.044
                    }),
                "{} {angle} {:?}",
                rig.id,
                hits.iter()
                    .map(|&v| w[jaw].local(v))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            );
            if angle == 0. {
                for part in [&upper, &lower] {
                    let bone: Vec<_> = part
                        .iter()
                        .copied()
                        .filter(|t| t.material != Material::Solid(surface::TOOTH))
                        .collect();
                    let mut count = 0;
                    for tooth in mesh[..split]
                        .split(|t| {
                            t.material != Material::Solid(surface::TOOTH) || t.bone != part[0].bone
                        })
                        .filter(|s| !s.is_empty())
                    {
                        count += 1;
                        assert!(
                            !contacts(&bone, &tooth.iter().collect::<Vec<_>>()).is_empty(),
                            "{} {} {count}",
                            rig.id,
                            rig.bones[part[0].bone].id
                        );
                    }
                    assert_eq!(count, 22);
                }
            }
            for id in ["fang.L", "fang.R"] {
                let fang = parts(index(id));
                assert!(
                    !contacts(&upper, &fang).is_empty()
                        && contacts(&lower, &fang).is_empty()
                        && contacts(&fang, &muscles).is_empty(),
                    "{} {angle} {id}",
                    rig.id
                );
            }
            for id in ["horn.L", "horn.R"] {
                let i = index(id);
                let horn = parts(i);
                let base = contacts(&upper, &horn);
                let muscle = contacts(&horn, &muscles);
                assert!(
                    !base.is_empty()
                        && base
                            .iter()
                            .all(|&p| w[i].local(p).1 < 0.30 * rig.bones[i].length),
                    "{} {id}",
                    rig.id
                );
                assert!(muscle.is_empty(), "{} {angle} {id}", rig.id);
            }
        }
    }
}
#[test]
fn flight_has_a_fast_power_stroke_and_folded_recovery() {
    for rig in models().into_iter().filter(|r| r.patagium) {
        let i = rig
            .animations
            .iter()
            .position(|a| a.id == "flight")
            .unwrap();
        let clip = &rig.animations[i];
        assert!(clip.smooth && clip.r#loop);
        assert_eq!(clip.duration, if rig.id == "wyvern" { 1.64 } else { 1.91 });
        assert_eq!(
            clip.translation[0][1..],
            clip.translation.last().unwrap()[1..]
        );
        for side in ["L", "R"] {
            let index = |part: &str| rig.bone_index(&format!("{part}.{side}")).unwrap();
            let mut angles = Vec::new();
            let mut tips = Vec::new();
            let mut areas = Vec::new();
            let mut lift = Vec::new();
            for k in 0..=128 {
                let pose = rig.sample_animation(i, clip.duration * k as f32 / 128.);
                let w = world_transforms(&rig, &pose);
                let tip = |j: usize| xf_point(w[j], Vec3(0., rig.bones[j].length, 0.));
                let shoulder = w[index("wing")].p;
                let arm = tip(index("wing")).sub(shoulder);
                let end = tip(index("digit2_2")).sub(shoulder);
                angles.push((arm.1 / arm.len()).asin().to_degrees());
                tips.push(end);
                lift.push(shoulder.1);
                // Сумма проекций треугольников перепонки на горизонтальную плоскость.
                let mut membrane = Vec::new();
                surface::wing_membrane(&mut membrane, &rig, &w, side).unwrap();
                areas.push(
                    membrane
                        .iter()
                        .map(|t| {
                            let [a, b, c] = t.p;
                            b.sub(a).cross(c.sub(a)).1.abs() * 0.5
                        })
                        .sum::<f32>(),
                );
                for digit in 2..=5 {
                    let x = tip(index(&format!("digit{digit}_2"))).0;
                    assert!(
                        if side == "L" { x > 0. } else { x < 0. },
                        "{} {k} {digit}",
                        rig.id
                    );
                }
            }
            let speeds: Vec<_> = angles
                .windows(2)
                .map(|a| (a[1] - a[0]) * 128. / clip.duration)
                .collect();
            let down = -speeds.iter().copied().fold(0., f32::min);
            let up = speeds.iter().copied().fold(0., f32::max);
            let low = angles
                .iter()
                .enumerate()
                .min_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            let tip_low = tips
                .iter()
                .enumerate()
                .min_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
                .unwrap()
                .0;
            println!("{} {side} angles {:.1}..{:.1} deg, speed {down:.1}/{up:.1} deg/s, low {low}/{tip_low}, area {:.2}/{:.2}, lift {:.3}, sweep {:.3}",rig.id,angles[low],angles[0],areas[32],areas[88],lift[56]-lift[16],tips[16].2-tips[48].2);
            assert!(angles[0] > 40. && angles[low] < -25. && (40..56).contains(&low));
            assert!(down > 1.3 * up && (low + 2..low + 21).contains(&tip_low));
            assert!(tips[16].2 - tips[48].2 > 0.45 && lift[56] > lift[16] + 0.12);
            assert!(areas[32] > 1.35 * areas[88]);
            assert!(
                speeds.windows(2).all(|s| (s[1] - s[0]).abs() < 55.)
                    && (speeds[0] - speeds[127]).abs() < 55.
            );
            assert!(tips.windows(2).all(|t| t[0].sub(t[1]).len() < 0.45));
        }
    }
}
