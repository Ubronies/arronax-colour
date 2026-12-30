//! Предпросмотр материала на сфере в линейном RGB.

use crate::color::Rgb;
use image::{Rgba, RgbaImage};
use std::sync::LazyLock;

const ENCODING_STEPS: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Light {
    pub color: Rgb,
    pub intensity: f32,
    pub azimuth: f32,
    pub elevation: f32,
    pub enabled: bool,
}

struct Beam {
    energy: [f32; 3],
    direction: [f32; 3],
    half: [f32; 3],
}

impl Light {
    fn beam(self, view: impl Fn([f32; 3]) -> [f32; 3]) -> Option<Beam> {
        if !self.enabled || self.intensity <= 0.0 {
            return None;
        }
        let intensity = self.intensity.clamp(0.0, 2.0);
        let azimuth = self.azimuth.clamp(-180.0, 180.0).to_radians();
        let elevation = self.elevation.clamp(-90.0, 90.0).to_radians();
        let direction = view([
            azimuth.sin() * elevation.cos(),
            elevation.sin(),
            azimuth.cos() * elevation.cos(),
        ]);
        let half = [direction[0], direction[1], direction[2] + 1.0];
        let half_length = dot(half, half).sqrt().max(f32::EPSILON);
        let half = half.map(|v| v / half_length);
        Some(Beam {
            energy: linear(self.color).map(|c| c * intensity),
            direction,
            half,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SphereParams {
    pub neutral: bool,
    #[serde(skip)]
    pub size: i32,
    pub material: i32,
    pub base: Rgb,
    pub lights: [Light; 3],
    pub reflection: Rgb,
    pub roughness: f32,
}

fn linear(rgb: Rgb) -> [f32; 3] {
    [rgb.r, rgb.g, rgb.b].map(|channel| {
        let value = f32::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn srgb(value: f32) -> u8 {
    static TABLE: LazyLock<[u8; ENCODING_STEPS + 1]> = LazyLock::new(|| {
        std::array::from_fn(|index| {
            let value = index as f32 / ENCODING_STEPS as f32;
            let encoded = if value <= 0.003_130_8 {
                12.92 * value
            } else {
                1.055 * value.powf(1.0 / 2.4) - 0.055
            };
            (255.0 * encoded).round() as u8
        })
    });
    TABLE[(value.clamp(0.0, 1.0) * ENCODING_STEPS as f32).round() as usize]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

// Линейные полутона и плавное сжатие ярких бликов после суммирования всех источников.
fn tone(value: f32) -> f32 {
    if value <= 0.7 {
        value
    } else {
        1.0 - 0.09 / (value - 0.4)
    }
}

pub fn render(params: SphereParams) -> RgbaImage {
    render_view(params, 0.0, 0.0)
}

pub fn render_view(mut params: SphereParams, yaw: f32, pitch: f32) -> RgbaImage {
    let (sy, cy) = yaw.to_radians().sin_cos();
    let (sp, cp) = pitch.to_radians().sin_cos();
    let view = |[x, y, z]: [f32; 3]| {
        let depth = x * sy + z * cy;
        [x * cy - z * sy, y * cp - depth * sp, y * sp + depth * cp]
    };
    if params.neutral {
        params.reflection = Rgb::new(255, 255, 255);
        for light in &mut params.lights {
            light.color = params.reflection;
        }
    }
    let base = linear(params.base);
    let lights: Vec<_> = params
        .lights
        .into_iter()
        .filter_map(|light| light.beam(view))
        .collect();
    let reflection = linear(params.reflection);
    let roughness = params.roughness.clamp(0.0, 1.0);
    let (diffuse, gloss, reflectivity, roughness) = match params.material {
        1 => (0.90, 0.72, 0.42, 0.09 + 0.82 * roughness),
        2 => (0.03, 1.10, 0.98, 0.08 + 0.84 * roughness),
        _ => (0.97, 0.15, 0.15, 0.45 + 0.50 * roughness),
    };
    let highlight_power = 2.0 + 2.0 / (roughness * roughness);
    let environment_power = 2.0 + 0.45 / (roughness * roughness);
    let specular_color = if params.material == 2 { base } else { [1.0; 3] };
    // Ограничиваем стоимость кадра на больших мониторах.
    let size = params.size.clamp(96, 560) as u32;
    let center = size as f32 * 0.5;
    let radius = size as f32 * 0.455;
    let softbox_direction = view([0.72, 0.48, 0.50]);

    RgbaImage::from_fn(size, size, |x, y| {
        let nx = (x as f32 + 0.5 - center) / radius;
        let ny = (center - y as f32 - 0.5) / radius;
        let distance_squared = nx * nx + ny * ny;
        let coverage = (0.5 + (1.0 - distance_squared.sqrt()) * radius).clamp(0.0, 1.0);
        if coverage == 0.0 {
            let shadow = (1.0 - 1.8 * nx * nx - ((ny + 1.0) * 11.0).powi(2)).max(0.0);
            return Rgba([0, 0, 0, (155.0 * shadow.powi(3)) as u8]);
        }

        let nz = (1.0 - distance_squared).max(0.0).sqrt();
        let normal = [nx, ny, nz];
        let reflected_view = [2.0 * nz * nx, 2.0 * nz * ny, 2.0 * nz * nz - 1.0];
        // Мягкий студийный источник проявляет форму блика даже при выключенной лампе.
        let softbox = dot(reflected_view, softbox_direction)
            .clamp(0.0, 1.0)
            .powf(environment_power);
        let edge = (1.0 - nz).powi(3);
        let environment = reflectivity * (0.055 + 0.61 * softbox + 0.16 * edge);
        let mut radiance: [f32; 3] = std::array::from_fn(|i| {
            0.047 * diffuse * base[i] + specular_color[i] * environment * reflection[i]
        });
        for light in &lights {
            let incident = dot(normal, light.direction);
            if incident <= 0.0 {
                continue;
            }
            let highlight = gloss
                * dot(normal, light.half)
                    .clamp(0.0, 1.0)
                    .powf(highlight_power);
            for i in 0..3 {
                radiance[i] += light.energy[i]
                    * incident
                    * (0.89 * diffuse * base[i] + specular_color[i] * highlight);
            }
        }
        let [r, g, b] = radiance.map(|v| srgb(tone(v)));
        Rgba([r, g, b, (coverage * 255.0).round() as u8])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 400;

    fn sample() -> SphereParams {
        let key = Light {
            color: Rgb::new(255, 232, 199),
            intensity: 1.0,
            azimuth: -40.0,
            elevation: 29.0,
            enabled: true,
        };
        let off = Light {
            enabled: false,
            ..key
        };
        SphereParams {
            neutral: false,
            size: SIZE as i32,
            material: 1,
            base: Rgb::new(72, 166, 147),
            lights: [key, off, off],
            reflection: Rgb::new(171, 209, 250),
            roughness: 0.32,
        }
    }

    #[test]
    fn orbit_changes_lighting_but_preserves_the_silhouette() {
        let original = render(sample());
        let moved = render_view(sample(), 65.0, -25.0);
        assert_ne!(original, moved);
        assert!(original
            .pixels()
            .zip(moved.pixels())
            .all(|(a, b)| a[3] == b[3]));
    }

    #[test]
    fn camera_moves_softbox_even_with_lights_off() {
        let mut scene = sample();
        scene.lights[0].enabled = false;
        assert_ne!(render(scene), render_view(scene, 90., 0.));
        assert_ne!(render(scene), render_view(scene, 0., 45.));
        scene.reflection = Rgb::new(0, 0, 0);
        assert_eq!(render(scene), render_view(scene, 90., 45.));
        scene.lights[0].enabled = true;
        assert_ne!(render(scene), render_view(scene, 90., 45.));
    }

    #[test]
    fn sphere_has_opaque_center_and_transparent_corners() {
        let image = render(sample());
        assert_eq!(image.get_pixel(0, 0)[3], 0);
        assert_eq!(image.get_pixel(SIZE / 2, SIZE / 2)[3], 255);
        assert!(image.pixels().any(|pixel| (1..255).contains(&pixel[3])));
    }

    #[test]
    fn changing_appearance_changes_the_render() {
        let original = render(sample());
        for variant in [
            SphereParams {
                base: Rgb::new(210, 90, 74),
                ..sample()
            },
            SphereParams {
                reflection: Rgb::new(255, 100, 172),
                ..sample()
            },
            SphereParams {
                roughness: 0.82,
                ..sample()
            },
            SphereParams {
                material: 0,
                ..sample()
            },
            SphereParams {
                material: 2,
                ..sample()
            },
        ] {
            assert_ne!(original.as_raw(), render(variant).as_raw());
        }
    }

    #[test]
    fn each_light_respects_its_own_settings() {
        let key = sample().lights[0];
        let reference = render(sample());
        for i in 0..3 {
            let mut params = sample();
            params.lights.swap(0, i);
            assert_eq!(render(params), reference);
            for variant in [
                Light {
                    color: Rgb::new(119, 142, 255),
                    ..key
                },
                Light {
                    intensity: 0.5,
                    ..key
                },
                Light {
                    azimuth: 35.0,
                    ..key
                },
                Light {
                    elevation: -49.0,
                    ..key
                },
            ] {
                let mut params = sample();
                params.lights.swap(0, i);
                params.lights[i] = variant;
                assert_ne!(render(params), reference);
            }
        }
    }

    #[test]
    fn lamps_add_in_linear_rgb_without_repeating_the_environment() {
        let key = sample().lights[0];
        let red = Light {
            color: Rgb::new(255, 0, 0),
            intensity: 0.4,
            ..key
        };
        let blue = Light {
            color: Rgb::new(0, 0, 255),
            ..red
        };
        let off = Light {
            enabled: false,
            ..key
        };
        let mut scene = sample();
        scene.lights = [red, blue, off];
        let combined = render(scene);
        let mut scene = sample();
        scene.lights[0] = Light {
            color: Rgb::new(255, 0, 255),
            ..red
        };
        assert_eq!(combined, render(scene));
        let mut scene = sample();
        scene.lights = [red, red, off];
        let doubled = render(scene);
        let mut scene = sample();
        scene.lights[0] = Light {
            intensity: 0.8,
            ..red
        };
        for (a, b) in doubled.as_raw().iter().zip(render(scene).as_raw()) {
            assert!(a.abs_diff(*b) <= 1);
        }
    }

    #[test]
    fn disabled_lights_leave_only_the_studio_environment() {
        let mut scene = sample();
        scene.lights[0].enabled = false;
        let unlit = render(scene);
        let mut scene = sample();
        scene.lights[0].intensity = 0.0;
        assert_eq!(unlit, render(scene));
        let mut scene = sample();
        scene.lights[0].enabled = false;
        scene.reflection = Rgb::new(0, 0, 0);
        assert_ne!(unlit, render(scene));
    }

    #[test]
    fn bright_lights_keep_highlight_detail() {
        assert_eq!(tone(0.5), 0.5);
        let values = [0.7, 1.0, 2.0, 4.0, 6.0].map(|v| srgb(tone(v)));
        assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
        let mut scene = sample();
        scene.base = Rgb::new(255, 255, 255);
        scene.lights = [Light {
            color: scene.base,
            intensity: 2.0,
            azimuth: 0.0,
            elevation: 0.0,
            enabled: true,
        }; 3];
        let frame = render(scene);
        assert!(frame.get_pixel(SIZE / 2, SIZE / 2)[0] > frame.get_pixel(SIZE / 5, SIZE / 2)[0]);
    }
}
