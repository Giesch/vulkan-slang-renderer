// GENERATED FILE (do not edit directly)

//! shared types from slang module: ray_march_camera.slang

#[allow(unused_imports)]
use eros::IntoUnion as _;
use serde::Serialize;

use super::mltrs::Projection;
#[allow(unused_imports)]
use mltrs::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, GpuReadErrors, InvalidGpuEnumTag};
#[allow(unused_imports)]
use mltrs::renderer::render_graph::GPUWrite;

// glam must be built without its scalar-math feature (GPU layouts need align-16 Vec4)
const _: () = assert!(std::mem::align_of::<glam::Vec4>() == 16);

#[derive(Debug, Clone, Copy, Serialize)]
#[repr(C, align(16))]
pub struct RayMarchCamera {
    pub inverse_view_proj: Projection,
    pub position: glam::Vec3,
    pub _padding_0: [u8; 4],
}

impl GPUWrite for RayMarchCamera {}
const _: () = assert!(std::mem::size_of::<RayMarchCamera>() == 80);
const _: () = assert!(std::mem::offset_of!(RayMarchCamera, inverse_view_proj) == 0);
const _: () = assert!(std::mem::size_of::<Projection>() == 64);
const _: () = assert!(std::mem::offset_of!(RayMarchCamera, position) == 64);
const _: () = assert!(std::mem::size_of::<glam::Vec3>() == 12);

impl GPURead for RayMarchCamera {
    const GPU_SIZE: usize = 80;

    fn read_gpu(bytes: &[u8]) -> eros::Result<Self, GpuReadErrors> {
        if bytes.len() != Self::GPU_SIZE {
            return Err(GpuByteLengthMismatch {
                type_name: "RayMarchCamera",
                expected: Self::GPU_SIZE,
                actual: bytes.len(),
            })
            .union();
        }

        Ok(Self {
            inverse_view_proj: GPURead::read_gpu(&bytes[0..64])?,
            position: glam::Vec3::from_array(<[f32; 3] as GPURead>::read_gpu(&bytes[64..76])?),
            _padding_0: [0; 4],
        })
    }
}
