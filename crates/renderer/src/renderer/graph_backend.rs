//! Renderer implementation of the graph's backend contracts.

use mltrs_render_graph::backend::{
    BackendTypes, BindingLookup, BufferAddressKind, IndexedIndirectArgs,
};

use super::error::{
    DrawError, GraphImageError, IndexBufferNotLive, IndirectRejected, UploadRejected,
};
use super::pipeline::PipelineIndex;
use super::{DrawIndexedIndirectCommand, MAX_FRAMES_IN_FLIGHT, Renderer};

impl BindingLookup for Renderer {
    fn buffer_address(&self, kind: BufferAddressKind, index: usize) -> u64 {
        match kind {
            BufferAddressKind::Current => self
                .storage_buffers
                .device_address_by_index(index, self.flight_slot),
            BufferAddressKind::Previous => {
                let previous = (self.flight_slot + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT;

                self.storage_buffers
                    .device_address_by_index(index, previous)
            }
            BufferAddressKind::Singleton => self.singleton_buffers.device_address_by_index(index),
        }
    }
}

impl mltrs_render_graph::backend::PreparationBackend for Renderer {
    type PrepareError = GraphImageError;

    fn max_image_dimension_2d(&self) -> u32 {
        self.physical_device_properties
            .limits
            .max_image_dimension2_d
    }

    fn prepare_image(
        &mut self,
        width: u32,
        height: u32,
        format: mltrs_render_graph::backend::GraphFormat,
    ) -> Result<(mltrs_render_graph::backend::PhysicalImage, Self::Resource), Self::PrepareError>
    {
        use super::ToVk;
        use eros::ReshapeUnion as _;
        let storage = self
            .create_storage_texture(width, height, format.to_vk())
            .map_err(eros::ErrorUnion::adapter)?;
        self.clear_storage_texture(&storage)
            .widen()
            .map_err(eros::ErrorUnion::adapter)?;
        let sampled = self
            .storage_texture_as_sampled(&storage)
            .widen()
            .map_err(eros::ErrorUnion::adapter)?;
        let image = mltrs_render_graph::backend::PhysicalImage {
            storage: storage.bindless_handle(),
            sampled: sampled.bindless_handle(),
        };

        Ok((image, (storage, sampled)))
    }
}

impl BackendTypes for Renderer {
    type IndirectCommand = DrawIndexedIndirectCommand;
    type Resource = (
        super::storage_texture::StorageTextureHandle,
        super::texture::TextureHandle,
    );
}

impl mltrs_render_graph::backend::FrameLookup for Renderer {
    fn uniform_live(&self, index: usize) -> bool {
        self.uniform_buffers.contains(index)
    }

    fn storage_live(&self, index: usize) -> bool {
        self.storage_buffers.contains(index)
    }

    fn singleton_live(&self, index: usize) -> bool {
        self.singleton_buffers.contains(index)
    }

    fn index_buffer_live(&self, index: usize) -> bool {
        self.index_buffers.contains(index)
    }

    fn index_count(&self, index: usize) -> u32 {
        self.index_buffers
            .get_by_index(index)
            .map_or(0, |index_buffer| index_buffer.index_count)
    }
}

impl mltrs_render_graph::backend::FrameBackend for super::FrameRenderer<'_> {
    type Backend = Renderer;
    type Error = DrawError;

    fn lookup(&self) -> &dyn mltrs_render_graph::backend::FrameLookup {
        self.renderer
    }

    fn submit(
        mut self,
        batch: mltrs_render_graph::commands::CommandBatch,
        on_submitted: impl FnOnce(),
    ) -> Result<(), Self::Error> {
        use super::pipeline::{ComputePipelineIndex, GraphicsPipelineIndex, PickingPipelineHandle};
        use mltrs_render_graph::commands::DrawCallConfig as Logical;
        fn push(
            value: &mltrs_render_graph::commands::PushConstantBytes,
        ) -> super::PushConstantBytes {
            let src = value.as_slice();
            let mut bytes = [0; 128];
            bytes[..src.len()].copy_from_slice(src);

            super::PushConstantBytes {
                bytes,
                len: src.len() as u32,
            }
        }

        // Validate every destination before queueing work or entering the infallible
        // post-wait callback. Slot IDs/types/capacities are untrusted public inputs.
        let writes = validate_uploads(&batch, |uniform, index| {
            let gpu = &self.renderer;
            if uniform {
                gpu.uniform_buffers.upload_target(index, gpu.flight_slot)
            } else {
                gpu.storage_buffers.upload_target(index, gpu.flight_slot)
            }
        })?;
        for (pipeline, groups, constants) in batch.dispatches() {
            self.queue_dispatch_raw(
                ComputePipelineIndex::from_raw(*pipeline),
                *groups,
                constants.as_ref().map(push),
            );
        }

        for draw in batch.draws() {
            let index_buffer = |index: usize| {
                self.renderer
                    .index_buffers
                    .get_by_index(index)
                    .map(|index_buffer| index_buffer.buffer)
                    .ok_or_else(|| {
                        let error: eros::ErrorUnion =
                            eros::ErrorUnion::new(IndexBufferNotLive { index });

                        DrawError::from(error)
                    })
            };
            let draw_call = match draw.draw_call() {
                Logical::VertexCount(count) => super::DrawCallConfig::VertexCount(count),
                Logical::Indexed {
                    index_buffer: index,
                    first_index,
                    index_count,
                } => super::DrawCallConfig::Indexed {
                    index_buffer: index_buffer(index)?,
                    first_index,
                    index_count,
                },
                Logical::IndexedIndirect {
                    index_buffer: index,
                    request,
                } => {
                    let index_buffer = index_buffer(index)?;
                    let (buffer, byte_size) = self
                        .renderer
                        .storage_buffers
                        .live_buffer(request.buffer(), self.renderer.flight_slot)
                        .ok_or(IndirectRejected::BufferNotLive)?;
                    validate_indirect_layout(
                        request.element_size(),
                        request.alignment(),
                        request.stride(),
                        request.offset(),
                        request.draw_count(),
                        byte_size,
                        self.renderer
                            .physical_device_properties
                            .limits
                            .max_draw_indirect_count,
                    )?;

                    super::DrawCallConfig::IndexedIndirect {
                        index_buffer,
                        args_buffer: buffer,
                        offset: request.offset(),
                        draw_count: request.draw_count(),
                    }
                }
            };
            self.pending_draws.push(super::PendingDrawCommand::Draw {
                pipeline_index: GraphicsPipelineIndex::from_raw(draw.pipeline_index()),
                draw_call,
                push_constants: draw.push_constants().map(push),
            });
        }

        let picking = batch.picking().map(|pick| super::PickingDrawConfig {
            picking_handle: PickingPipelineHandle {
                index: GraphicsPipelineIndex::from_raw(pick.pipeline_index()),
            },
            mouse_pixel: pick
                .position()
                .map(|coord| (coord * self.renderer.render_scale) as u32),
        });

        self.draw_frame_with_submission(
            picking,
            |_gpu| {
                for (src, dst) in writes {
                    // SAFETY: preflight checked the live, writable, mapped destination
                    // and its logical capacity. The consuming frame exclusively borrows
                    // Renderer, keeping these allocations alive and unchanged through
                    // the flight-slot wait. Staging owns separate source memory; byte
                    // alignment is one and MaybeUninit preserves source padding.
                    unsafe {
                        std::ptr::copy_nonoverlapping(src.as_ptr(), dst, src.len());
                    }
                }
            },
            on_submitted,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UploadKind {
    Uniform,
    Storage,
    ReadOnly,
}

#[derive(Clone, Copy)]
pub(super) struct UploadTarget {
    pub(super) byte_size: u64,
    pub(super) mapped_mem: *mut std::ffi::c_void,
    pub(super) kind: UploadKind,
}

type ValidatedWrite<'a> = (
    &'a [std::mem::MaybeUninit<u8>],
    *mut std::mem::MaybeUninit<u8>,
);

fn validate_uploads(
    batch: &mltrs_render_graph::commands::CommandBatch,
    mut lookup: impl FnMut(bool, usize) -> Option<UploadTarget>,
) -> Result<Vec<ValidatedWrite<'_>>, UploadRejected> {
    let mut writes = Vec::new();
    let mut result = Ok(());
    batch.visit_writes(|uniform, index, src| {
        if result.is_err() {
            return;
        }

        result = (|| {
            let target = lookup(uniform, index).ok_or(UploadRejected::NotLive { index })?;
            let expected = if uniform {
                UploadKind::Uniform
            } else {
                UploadKind::Storage
            };
            if target.kind != expected {
                return Err(UploadRejected::IncompatibleKind { index });
            }
            if target.mapped_mem.is_null() {
                return Err(UploadRejected::Unmapped { index });
            }
            // a length that does not fit u64 can never fit the capacity
            let bytes = u64::try_from(src.len()).unwrap_or(u64::MAX);
            let fits = if uniform {
                bytes == target.byte_size
            } else {
                bytes <= target.byte_size
            };
            if !fits {
                return Err(UploadRejected::SizeMismatch {
                    index,
                    bytes: src.len(),
                    capacity: target.byte_size,
                });
            }
            writes.push((src, target.mapped_mem.cast()));

            Ok(())
        })();
    });
    result?;

    Ok(writes)
}

fn validate_indirect_layout(
    size: usize,
    alignment: usize,
    stride: usize,
    offset: u64,
    count: u32,
    byte_size: u64,
    max_count: u32,
) -> Result<(), IndirectRejected> {
    if !(size == size_of::<DrawIndexedIndirectCommand>()
        && alignment == align_of::<DrawIndexedIndirectCommand>()
        && stride == size)
    {
        return Err(IndirectRejected::LayoutMismatch);
    }
    if !(offset.is_multiple_of(alignment as u64)
        && offset.is_multiple_of(4)
        && stride.is_multiple_of(4))
    {
        return Err(IndirectRejected::Misaligned);
    }
    // multiDrawIndirect is required and enabled during device creation.
    if !(count > 0 && count <= max_count) {
        return Err(IndirectRejected::DrawCountOutOfRange {
            count,
            max: max_count,
        });
    }
    let end = u64::from(count - 1)
        .checked_mul(stride as u64)
        .and_then(|bytes| bytes.checked_add(size as u64))
        .and_then(|bytes| offset.checked_add(bytes));
    if !end.is_some_and(|end| end <= byte_size) {
        return Err(IndirectRejected::ExceedsAllocation);
    }
    Ok(())
}

impl IndexedIndirectArgs for DrawIndexedIndirectCommand {
    fn index_count(&self) -> u32 {
        self.index_count
    }

    fn instance_count(&self) -> u32 {
        self.instance_count
    }

    fn first_index(&self) -> u32 {
        self.first_index
    }

    fn vertex_offset(&self) -> i32 {
        self.vertex_offset
    }

    fn first_instance(&self) -> u32 {
        self.first_instance
    }
}

#[cfg(test)]
mod upload_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indirect_buffer_layout_ranges() {
        let valid = |offset, count, bytes, max| {
            validate_indirect_layout(20, 4, 20, offset, count, bytes, max)
        };
        assert!(valid(20, 2, 60, 2).is_ok());
        assert!(valid(20, 2, 59, 2).is_err());
        assert!(valid(2, 1, 60, 2).is_err());
        assert!(valid(0, 0, 60, 2).is_err());
        assert!(valid(0, 3, 60, 2).is_err());
        assert!(valid(u64::MAX - 3, 1, u64::MAX, 2).is_err());
        assert!(validate_indirect_layout(24, 4, 24, 0, 1, 60, 2).is_err());
        assert!(validate_indirect_layout(20, 8, 20, 0, 1, 60, 2).is_err());
        assert!(validate_indirect_layout(20, 4, 24, 0, 1, 60, 2).is_err());
    }
}
