//! Консервативная маска переднего плана. Цвета запроса не участвуют в выделении.
use super::dist;
use crate::color::Rgb;
use image::RgbaImage;

const SIDE: usize = 96;
const AREA: usize = SIDE * SIDE;

fn neighbors(i: usize) -> impl Iterator<Item = usize> {
    let x = i % SIDE;
    [
        (x > 0).then(|| i - 1),
        (x + 1 < SIDE).then_some(i + 1),
        (i >= SIDE).then(|| i - SIDE),
        (i + SIDE < AREA).then_some(i + SIDE),
    ]
    .into_iter()
    .flatten()
}

/// Сетка нужна только для оценки и палитры. Превью и оригинал не меняются.
pub(super) fn foreground(img: &RgbaImage) -> Option<RgbaImage> {
    let (w, h) = img.dimensions();
    if w < 2 || h < 2 {
        return None;
    }
    let at = |i: u32, n: u32| (i as u64 * (n - 1) as u64 / (SIDE - 1) as u64) as u32;
    let mut grid = RgbaImage::from_fn(SIDE as u32, SIDE as u32, |x, y| {
        *img.get_pixel(at(x, w), at(y, h))
    });
    let border: Vec<_> = (0..AREA)
        .filter(|&i| i % SIDE == 0 || i % SIDE == SIDE - 1 || !(SIDE..AREA - SIDE).contains(&i))
        .collect();
    let mut visible: Vec<_> = grid.pixels().map(|p| p[3] >= 128).collect();
    let opaque = border.iter().filter(|&&i| visible[i]).count();
    if opaque * 5 > border.len() {
        // Рваная рамка и пёстрые края не дают надёжного образца фона.
        if opaque * 10 < border.len() * 9 {
            return None;
        }
        let labs: Vec<_> = grid
            .pixels()
            .map(|p| Rgb::new(p[0], p[1], p[2]).oklab())
            .collect();
        let bg = border
            .iter()
            .step_by(12)
            .copied()
            .filter(|&i| visible[i])
            .map(|i| labs[i])
            .find(|&c| {
                border
                    .iter()
                    .filter(|&&i| visible[i] && dist(c, labs[i]) < 0.06)
                    .count()
                    * 5
                    >= border.len() * 4
            })?;
        // Удаляем только фон, связанный с краем. Пятна того же цвета внутри сохраняем.
        let mut stack = border.clone();
        while let Some(i) = stack.pop() {
            if visible[i] && dist(bg, labs[i]) < 0.085 {
                visible[i] = false;
                stack.extend(neighbors(i));
            }
        }
        // Плавный градиент тоже может иметь однотонную рамку, но у него нет контура.
        let (mut edges, mut sharp) = (0, 0);
        for i in 0..AREA {
            if visible[i] {
                for j in neighbors(i).filter(|&j| !visible[j]) {
                    edges += 1;
                    sharp += usize::from(dist(labs[i], labs[j]) > 0.075);
                }
            }
        }
        if edges == 0 || sharp * 2 < edges {
            return None;
        }
    }
    let count = visible.iter().filter(|&&v| v).count();
    if !(AREA / 20..=AREA * 9 / 10).contains(&count) {
        return None;
    }
    // У россыпи мелких деталей нет явного основного объекта.
    for seed in 0..AREA {
        if visible[seed] {
            let mut component = Vec::new();
            let mut stack = vec![seed];
            while let Some(i) = stack.pop() {
                if std::mem::take(&mut visible[i]) {
                    component.push(i);
                    stack.extend(neighbors(i));
                }
            }
            if component.len() * 2 > count && component.len() >= AREA / 20 {
                visible.fill(false);
                for i in component {
                    visible[i] = true;
                }
                for (p, keep) in grid.pixels_mut().zip(visible) {
                    if !keep {
                        p[3] = 0;
                    }
                }
                return Some(grid);
            }
        }
    }
    None
}
