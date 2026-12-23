use super::Quality;

const SOFTWARE: [&str; 5] = [
    "swiftshader",
    "llvmpipe",
    "lavapipe",
    "basic render",
    "software",
];
const LARGE_CANVAS_PIXELS: u32 = 3840 * 2160;
const GIB: u64 = 1 << 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdapterProfile<'a> {
    pub name: &'a str,
    pub device_type: wgpu::DeviceType,
    pub max_texture_dimension: u32,
    pub max_buffer_size: u64,
}

impl<'a> AdapterProfile<'a> {
    pub fn of(info: &'a wgpu::AdapterInfo, limits: &wgpu::Limits) -> Self {
        Self {
            name: &info.name,
            device_type: info.device_type,
            max_texture_dimension: limits.max_texture_dimension_2d,
            max_buffer_size: limits.max_buffer_size,
        }
    }

    fn named(&self, names: &[&str]) -> bool {
        let lower = self.name.to_ascii_lowercase();
        names.iter().any(|name| lower.contains(name))
    }

    pub fn first_level(&self, canvas_pixels: u32) -> Quality {
        if self.device_type == wgpu::DeviceType::Cpu || self.named(&SOFTWARE) {
            return Quality::Minimum;
        }
        let level = if self.device_type == wgpu::DeviceType::DiscreteGpu {
            Quality::Full
        } else if self.named(&["apple"]) {
            if self.max_buffer_size < GIB {
                Quality::Low
            } else {
                Quality::Full
            }
        } else if self.device_type == wgpu::DeviceType::IntegratedGpu {
            Quality::Medium
        } else if self.max_texture_dimension < 8192 {
            Quality::Minimum
        } else if self.max_texture_dimension >= 16384 && self.max_buffer_size >= 2 * GIB {
            Quality::High
        } else {
            Quality::Low
        };
        if canvas_pixels > LARGE_CANVAS_PIXELS && level != Quality::Full {
            return level.lower().unwrap_or(level);
        }
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(
        name: &str,
        device_type: wgpu::DeviceType,
        texture: u32,
        buffer_gib: u64,
    ) -> AdapterProfile<'_> {
        AdapterProfile {
            name,
            device_type,
            max_texture_dimension: texture,
            max_buffer_size: buffer_gib * GIB,
        }
    }

    #[test]
    fn the_first_level_follows_the_adapter_and_canvas() {
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other};
        let cases = [
            (
                profile("Apple M5 Max", IntegratedGpu, 16384, 4),
                2_000_000,
                Quality::Full,
            ),
            (
                profile("NVIDIA GeForce RTX 4070", DiscreteGpu, 32768, 4),
                9_000_000,
                Quality::Full,
            ),
            (profile("apple", Other, 16384, 4), 9_000_000, Quality::Full),
            (
                AdapterProfile {
                    max_buffer_size: 2 * GIB - 4,
                    ..profile("apple", Other, 16384, 0)
                },
                9_000_000,
                Quality::Full,
            ),
            (
                AdapterProfile {
                    max_buffer_size: 2 * GIB / 3,
                    ..profile("apple", Other, 16384, 0)
                },
                2_000_000,
                Quality::Low,
            ),
            (profile("intel", Other, 16384, 4), 5_000_000, Quality::High),
            (profile("", Other, 16384, 4), 5_000_000, Quality::High),
            (profile("", Other, 16384, 4), 9_000_000, Quality::Medium),
            (profile("", Other, 16384, 1), 2_000_000, Quality::Low),
            (
                profile("Intel(R) UHD Graphics 620", IntegratedGpu, 16384, 1),
                9_000_000,
                Quality::Low,
            ),
            (profile("", Other, 4096, 1), 1_000_000, Quality::Minimum),
            (
                profile("SwiftShader Device", Other, 8192, 1),
                1_000_000,
                Quality::Minimum,
            ),
            (
                profile("llvmpipe", Cpu, 16384, 4),
                1_000_000,
                Quality::Minimum,
            ),
        ];
        for (adapter, pixels, expected) in cases {
            assert_eq!(
                adapter.first_level(pixels),
                expected,
                "{adapter:?} at {pixels} px"
            );
        }
    }
}
