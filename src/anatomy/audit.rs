use super::*;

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
                assert!(end("coracoid.").sub(pos("keel")).len() < 0.27);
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
fn contact([a, b, c]: [Vec3; 3], other: [Vec3; 3], gap: f32) -> bool {
    let n = b.sub(a).cross(c.sub(a));
    let tolerance = gap * n.len();
    if tolerance < 1e-12 {
        return false;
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
            return true;
        }
    }
    false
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
                let mut min = [f32::INFINITY; 3];
                let mut max = [f32::NEG_INFINITY; 3];
                for &Vec3(x, y, z) in mesh.iter().flatten() {
                    for (i, p) in [x, y, z].into_iter().enumerate() {
                        min[i] = min[i].min(p);
                        max[i] = max[i].max(p);
                    }
                }
                (min, max)
            })
            .collect();
        for (i, b) in rig.bones.iter().enumerate() {
            for j in 0..i {
                if component[i] == component[j] {
                    continue;
                }
                let (a, bounds_i) = bounds[i];
                let (c, bounds_j) = bounds[j];
                if (0..3).any(|k| a[k] > bounds_j[k] + gap || c[k] > bounds_i[k] + gap) {
                    continue;
                }
                let touches = faces[i].iter().any(|&u| {
                    faces[j]
                        .iter()
                        .any(|&v| contact(u, v, gap) || contact(v, u, gap))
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
            if b.id.starts_with("scapula.") {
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
