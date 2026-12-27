// GENERATED FILE (do not edit directly)

//! shared types from slang module: particle.slang

#[allow(unused_imports)]
use eros::IntoUnion as _;
use serde::Serialize;

#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
#[allow(unused_imports)]
use mltrs::renderer::render_graph::GPUWrite;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct Particle {
    pub position: glam::Vec2,
    pub velocity: glam::Vec2,
    pub color: glam::Vec4,
}

impl GPUWrite for Particle {}
const _: () = assert!(std::mem::size_of::<Particle>() == 32);
const _: () = assert!(std::mem::offset_of!(Particle, position) == 0);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);
const _: () = assert!(std::mem::offset_of!(Particle, velocity) == 8);
const _: () = assert!(std::mem::size_of::<glam::Vec2>() == 8);
const _: () = assert!(std::mem::offset_of!(Particle, color) == 16);
const _: () = assert!(std::mem::size_of::<glam::Vec4>() == 16);

impl GPURead for Particle {
    const GPU_SIZE: usize = 32;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        if bytes.len() != Self::GPU_SIZE {
            return Err(GpuByteLengthMismatch {
                type_name: "Particle",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            })
            .union();
        }

        Ok(Self {
            position: GPURead::read_gpu(&bytes[0..8])?,
            velocity: GPURead::read_gpu(&bytes[8..16])?,
            color: GPURead::read_gpu(&bytes[16..32])?,
        })
    }
}
