use std::ffi::c_void;
use std::marker::PhantomData;

use ash::vk;

use super::MAX_FRAMES_IN_FLIGHT;
use super::addr::ImmutableAddr;
use super::error::StorageBufferWriteRejected;

/// The element marker of a storage buffer created from bytes with a runtime
/// element stride. It is not `GPUWrite`, so typed writes cannot target it;
/// use the renderer's `*_bytes` helpers and graph uploads instead.
#[derive(Debug)]
pub struct BufferBytes;

/// A storage buffer that the CPU can update during frame execution.
///
/// Shader access is read-write; the name describes CPU update access, not memory placement.
#[derive(Debug)]
pub struct CpuUpdatedBufferHandle<T> {
    index: usize,
    len: u32,
    element_stride: u32,
    _phantom_data: PhantomData<T>,
}

#[expect(clippy::len_without_is_empty)] // vulkan does not allow allocating an empty buffer
impl<T> CpuUpdatedBufferHandle<T> {
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Bytes per element: `size_of::<T>()`, or the runtime stride of a
    /// `BufferBytes` buffer.
    pub fn element_stride(&self) -> u32 {
        self.element_stride
    }

    pub(super) fn index(&self) -> usize {
        self.index
    }
}

/// A storage buffer that nothing on the GPU ever writes
///
/// It can only mint `ImmutableAddr<T>` (never a writable `Addr<T>`).
///
/// The CPU may still update it between frames via `Gpu::write_immutable`
#[derive(Debug)]
pub struct ImmutableBufferHandle<T> {
    index: usize,
    len: u32,
    element_stride: u32,
    _phantom_data: PhantomData<T>,
}

#[expect(clippy::len_without_is_empty)] // vulkan does not allow allocating an empty buffer
impl<T> ImmutableBufferHandle<T> {
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Bytes per element: `size_of::<T>()`, or the runtime stride of a
    /// `BufferBytes` buffer.
    pub fn element_stride(&self) -> u32 {
        self.element_stride
    }

    pub(super) fn element_byte_offset(&self, index: u32) -> u64 {
        element_byte_offset(index, self.len, self.element_stride as usize)
    }

    pub(super) fn index(&self) -> usize {
        self.index
    }
}

/// A storage buffer uploaded once at creation and never written again
///
/// The difference between this and `ImmutableBufferHandle` is that a singleton
/// buffer is also immutable on the Rust side. This allows us to avoid making
/// a copy for each frame in flight, when data is not written to after GPU upload.
#[derive(Debug)]
pub struct SingletonBufferHandle<T> {
    index: usize,
    len: u32,
    element_stride: u32,
    _phantom_data: PhantomData<T>,
}

#[expect(clippy::len_without_is_empty)] // vulkan does not allow allocating an empty buffer
impl<T> SingletonBufferHandle<T> {
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Bytes per element: `size_of::<T>()`, or the runtime stride of a
    /// `BufferBytes` buffer.
    pub fn element_stride(&self) -> u32 {
        self.element_stride
    }

    pub(super) fn element_byte_offset(&self, index: u32) -> u64 {
        element_byte_offset(index, self.len, self.element_stride as usize)
    }

    pub(super) fn index(&self) -> usize {
        self.index
    }
}

/// A read-write storage buffer that the CPU writes only at setup, never from `gpu_update`
///
/// During the frame loop only the GPU touches it, reading and writing via
/// `Addr`/`ReadAddr`. That is what lets it mint a `Gpu::previous_addr` history
/// pointer, which no other handle can: reading the previous slot is only
/// meaningful for a buffer whose slots hold GPU output rather than whatever
/// the CPU last wrote there.
///
/// The write-after-read on the slot being reused — frame N's compute reads
/// slot s via `previous_addr` while frame N+1's compute writes it — is the one
/// hazard not covered by the frame_timeline wait. It is ordered by the barrier
/// at the top of every command buffer instead; see `record_command_buffer`.
///
/// Initialize with `Renderer::write_gpu_updated_all_frames`.
/// Synchronized diagnostic readback is supported; this is not a memory-placement guarantee.
#[derive(Debug)]
pub struct GpuUpdatedBufferHandle<T> {
    index: usize,
    len: u32,
    element_stride: u32,
    _phantom_data: PhantomData<T>,
}

#[expect(clippy::len_without_is_empty)] // vulkan does not allow allocating an empty buffer
impl<T> GpuUpdatedBufferHandle<T> {
    pub fn len(&self) -> u32 {
        self.len
    }

    /// Bytes per element: `size_of::<T>()`, or the runtime stride of a
    /// `BufferBytes` buffer.
    pub fn element_stride(&self) -> u32 {
        self.element_stride
    }

    pub(super) fn index(&self) -> usize {
        self.index
    }
}

pub(super) struct RawStorageBuffer {
    pub(super) buffer: vk::Buffer,
    pub(super) byte_size: u64,
    /// Set only for CPU-updated storage, never for immutable/GPU-updated handles.
    pub(super) graph_upload: bool,
    pub(super) allocation: vk_mem::Allocation,
    /// cached from the persistently-mapped allocation's info
    pub(super) mapped_mem: *mut c_void,
    /// cached at creation; stable for the buffer's whole life
    pub(super) device_address: vk::DeviceAddress,
}

// NOTE renderer has to enforce type safety for the stored generic T
// ordered first by handle index, then by frame
pub(super) struct StorageBufferStorage(Vec<Option<[RawStorageBuffer; MAX_FRAMES_IN_FLIGHT]>>);

impl StorageBufferStorage {
    pub(super) fn readback_buffer<T>(
        &self,
        // GPU-written output; CPU readback is synchronized by dispatch_readback.
        handle: &GpuUpdatedBufferHandle<T>,
        frame: usize,
    ) -> &RawStorageBuffer {
        &self.0[handle.index].as_ref().unwrap()[frame]
    }

    pub(super) fn contains(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(Option::is_some)
    }

    pub fn new() -> Self {
        Self(Default::default())
    }

    pub fn add<T>(
        &mut self,
        buffers_per_frame: [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT],
        len: u32,
        element_stride: u32,
    ) -> CpuUpdatedBufferHandle<T> {
        let buffers_per_frame = buffers_per_frame.map(|mut raw| {
            raw.graph_upload = true;
            raw
        });
        let handle = CpuUpdatedBufferHandle {
            index: self.0.len(),
            len,
            element_stride,
            _phantom_data: PhantomData::<T>,
        };

        self.0.push(Some(buffers_per_frame));

        handle
    }

    pub(super) fn get_device_address_for_frame<T>(
        &self,
        handle: &CpuUpdatedBufferHandle<T>,
        frame: usize,
    ) -> vk::DeviceAddress {
        self.0[handle.index].as_ref().unwrap()[frame].device_address
    }

    pub(super) fn get_mapped_mem_for_frame<T>(
        &mut self,
        handle: &mut CpuUpdatedBufferHandle<T>,
        frame: usize,
    ) -> *mut T {
        let raw_storage_buffer = &mut self.0[handle.index].as_mut().unwrap()[frame];
        raw_storage_buffer.mapped_mem as *mut T
    }

    #[expect(dead_code)]
    pub fn take<T>(
        &mut self,
        handle: CpuUpdatedBufferHandle<T>,
    ) -> [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT] {
        self.0[handle.index].take().unwrap()
    }

    pub fn add_immutable<T>(
        &mut self,
        buffers_per_frame: [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT],
        len: u32,
        element_stride: u32,
    ) -> ImmutableBufferHandle<T> {
        let buffers_per_frame = buffers_per_frame.map(|mut raw| {
            raw.graph_upload = false;
            raw
        });
        let handle = ImmutableBufferHandle {
            index: self.0.len(),
            len,
            element_stride,
            _phantom_data: PhantomData::<T>,
        };

        self.0.push(Some(buffers_per_frame));

        handle
    }

    pub(super) fn get_device_address_for_frame_immutable<T>(
        &self,
        handle: &ImmutableBufferHandle<T>,
        frame: usize,
    ) -> vk::DeviceAddress {
        self.0[handle.index].as_ref().unwrap()[frame].device_address
    }

    pub(super) fn vk_buffer_for_frame_immutable<T>(
        &self,
        handle: &ImmutableBufferHandle<T>,
        frame: usize,
    ) -> vk::Buffer {
        self.0[handle.index].as_ref().unwrap()[frame].buffer
    }

    /// The address of a single element, for pointing a shader at one struct in
    /// the buffer rather than at its base.
    ///
    /// The stride is `handle.element_stride()`, which is also what the
    /// allocation was sized with. For a typed handle that is `size_of::<T>()`,
    /// the slang std430 array stride by an existing test rather than by
    /// assumption: codegen emits `assert!(size_of::<T>() == expected_size)` and
    /// `pointer_pointee_spirv_layout` checks that same number against the
    /// emitted SPIR-V `ArrayStride`. For a `BufferBytes` handle it is the
    /// `element_stride` its creator passed.
    pub(super) fn get_element_device_address_for_frame_immutable<T>(
        &self,
        handle: &ImmutableBufferHandle<T>,
        frame: usize,
        index: u32,
    ) -> vk::DeviceAddress {
        self.get_device_address_for_frame_immutable(handle, frame)
            + handle.element_byte_offset(index)
    }

    pub(super) fn immutable_addr_for_frame<T>(
        &self,
        handle: &ImmutableBufferHandle<T>,
        frame: usize,
    ) -> ImmutableAddr<T> {
        let address = self.get_device_address_for_frame_immutable(handle, frame);
        ImmutableAddr::from_raw(address)
    }

    pub(super) fn immutable_element_addr_for_frame<T>(
        &self,
        handle: &ImmutableBufferHandle<T>,
        frame: usize,
        index: u32,
    ) -> ImmutableAddr<T> {
        let address = self.get_element_device_address_for_frame_immutable(handle, frame, index);
        ImmutableAddr::from_raw(address)
    }

    pub(super) fn get_mapped_mem_for_frame_immutable<T>(
        &mut self,
        handle: &mut ImmutableBufferHandle<T>,
        frame: usize,
    ) -> *mut T {
        let raw_storage_buffer = &mut self.0[handle.index].as_mut().unwrap()[frame];
        raw_storage_buffer.mapped_mem as *mut T
    }

    #[expect(dead_code)]
    pub fn take_immutable<T>(
        &mut self,
        handle: ImmutableBufferHandle<T>,
    ) -> [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT] {
        self.0[handle.index].take().unwrap()
    }

    // GPU-updated buffers also share this storage; their handle type is what
    // keeps them out of Gpu's per-frame CPU write methods.

    pub fn add_gpu_updated<T>(
        &mut self,
        buffers_per_frame: [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT],
        len: u32,
        element_stride: u32,
    ) -> GpuUpdatedBufferHandle<T> {
        let buffers_per_frame = buffers_per_frame.map(|mut raw| {
            raw.graph_upload = false;
            raw
        });
        let handle = GpuUpdatedBufferHandle {
            index: self.0.len(),
            len,
            element_stride,
            _phantom_data: PhantomData::<T>,
        };

        self.0.push(Some(buffers_per_frame));

        handle
    }

    pub(super) fn get_device_address_for_frame_gpu_updated<T>(
        &self,
        handle: &GpuUpdatedBufferHandle<T>,
        frame: usize,
    ) -> vk::DeviceAddress {
        self.0[handle.index].as_ref().unwrap()[frame].device_address
    }

    pub(super) fn get_mapped_mem_for_frame_gpu_updated<T>(
        &mut self,
        handle: &mut GpuUpdatedBufferHandle<T>,
        frame: usize,
    ) -> *mut T {
        let raw_storage_buffer = &mut self.0[handle.index].as_mut().unwrap()[frame];
        raw_storage_buffer.mapped_mem as *mut T
    }

    #[expect(dead_code)]
    pub fn take_gpu_updated<T>(
        &mut self,
        handle: GpuUpdatedBufferHandle<T>,
    ) -> [RawStorageBuffer; MAX_FRAMES_IN_FLIGHT] {
        self.0[handle.index].take().unwrap()
    }

    pub fn take_all(&mut self) -> Vec<[RawStorageBuffer; MAX_FRAMES_IN_FLIGHT]> {
        self.0
            .iter_mut()
            .filter_map(|option| option.take())
            .collect()
    }

    pub(super) fn device_address_by_index(&self, index: usize, frame: usize) -> vk::DeviceAddress {
        self.0[index].as_ref().unwrap()[frame].device_address
    }

    pub(super) fn upload_target(
        &self,
        index: usize,
        frame: usize,
    ) -> Option<super::graph_backend::UploadTarget> {
        let raw = self.0.get(index)?.as_ref()?.get(frame)?;
        Some(super::graph_backend::UploadTarget {
            byte_size: raw.byte_size,
            mapped_mem: raw.mapped_mem,
            kind: if raw.graph_upload {
                super::graph_backend::UploadKind::Storage
            } else {
                super::graph_backend::UploadKind::ReadOnly
            },
        })
    }

    /// Setup-time initialization of every flight slot's leading bytes;
    /// nothing may be in flight.
    pub(super) fn copy_bytes_all_frames(
        &mut self,
        index: usize,
        bytes: &[u8],
    ) -> Result<(), StorageBufferWriteRejected> {
        let buffers_per_frame = self.0[index]
            .as_mut()
            .ok_or(StorageBufferWriteRejected::NotLive { index })?;
        for raw in buffers_per_frame {
            let exceeds_capacity = bytes.len() as u64 > raw.byte_size;
            if exceeds_capacity {
                return Err(StorageBufferWriteRejected::ExceedsCapacity {
                    bytes: bytes.len(),
                    capacity: raw.byte_size,
                });
            }

            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), raw.mapped_mem.cast(), bytes.len());
            }
        }

        Ok(())
    }

    pub(super) fn live_buffer(&self, index: usize, frame: usize) -> Option<(vk::Buffer, u64)> {
        let raw = self.0.get(index)?.as_ref()?.get(frame)?;

        Some((raw.buffer, raw.byte_size))
    }
}

// Singleton buffers are intended for data that doesn't change after upload,
// and immutable for both the CPU and GPU
// NOTE renderer has to enforce type safety for the stored generic T
// ordered by handle index, with no per-frame dimension
pub(super) struct SingletonBufferStorage(Vec<Option<RawStorageBuffer>>);

impl SingletonBufferStorage {
    pub(super) fn contains(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(Option::is_some)
    }

    pub fn new() -> Self {
        Self(Default::default())
    }

    // this should not be callable after setup
    pub fn add<T>(
        &mut self,
        buffer: RawStorageBuffer,
        len: u32,
        element_stride: u32,
    ) -> SingletonBufferHandle<T> {
        let handle = SingletonBufferHandle {
            index: self.0.len(),
            len,
            element_stride,
            _phantom_data: PhantomData::<T>,
        };

        self.0.push(Some(buffer));

        handle
    }

    fn get_device_address<T>(&self, handle: &SingletonBufferHandle<T>) -> vk::DeviceAddress {
        self.0[handle.index].as_ref().unwrap().device_address
    }

    pub(super) fn addr<T>(&self, handle: &SingletonBufferHandle<T>) -> ImmutableAddr<T> {
        let address = self.get_device_address(handle);
        ImmutableAddr::from_raw(address)
    }

    pub(super) fn element_addr<T>(
        &self,
        handle: &SingletonBufferHandle<T>,
        index: u32,
    ) -> ImmutableAddr<T> {
        let address = self.get_device_address(handle) + handle.element_byte_offset(index);
        ImmutableAddr::from_raw(address)
    }

    #[expect(dead_code)]
    pub fn take<T>(&mut self, handle: SingletonBufferHandle<T>) -> RawStorageBuffer {
        self.0[handle.index].take().unwrap()
    }

    pub(super) fn device_address_by_index(&self, index: usize) -> vk::DeviceAddress {
        self.0[index].as_ref().unwrap().device_address
    }

    pub fn take_all(&mut self) -> Vec<RawStorageBuffer> {
        self.0
            .iter_mut()
            .filter_map(|option| option.take())
            .collect()
    }
}

/// byte offset of element `index` in a buffer of `len` elements of `stride` bytes
///
/// `assert!`, not `debug_assert!`, like the index-range check in
/// `queue_draw_index_range`: `robustBufferAccess` covers descriptor-bound
/// buffers and does *not* cover buffer device addresses, which bypass
/// descriptor bounds checking entirely. An out-of-range element address is
/// undefined behaviour and a plausible device loss, not a clamped read.
pub(super) fn element_byte_offset(index: u32, len: u32, stride: usize) -> u64 {
    assert!(
        index < len,
        "element index {index} out of bounds for buffer of {len} element(s)"
    );

    index as u64 * stride as u64
}

#[cfg(test)]
mod tests {
    use std::marker::PhantomData;

    use super::{BufferBytes, ImmutableBufferHandle, SingletonBufferHandle, element_byte_offset};
    use crate::renderer::render_graph::{ImmutableSlot, SingletonSlot};

    /// a non-power-of-two size, so a shift-vs-multiply mistake would show
    type Elem24 = [u8; 24];
    const _: () = assert!(std::mem::size_of::<Elem24>() == 24);

    fn singleton<T>(element_stride: u32) -> SingletonBufferHandle<T> {
        SingletonBufferHandle {
            index: 0,
            len: 4,
            element_stride,
            _phantom_data: PhantomData,
        }
    }

    fn immutable<T>(element_stride: u32) -> ImmutableBufferHandle<T> {
        ImmutableBufferHandle {
            index: 0,
            len: 4,
            element_stride,
            _phantom_data: PhantomData,
        }
    }

    #[test]
    fn handle_offsets_use_the_element_stride() {
        let singleton = singleton::<Elem24>(24);
        let immutable = immutable::<Elem24>(24);

        for index in 0..4 {
            let expected = index as u64 * 24;
            assert_eq!(singleton.element_byte_offset(index), expected);
            assert_eq!(immutable.element_byte_offset(index), expected);
        }
    }

    /// `BufferBytes` is zero-sized, so a byte buffer's slots must carry the
    /// runtime stride or every `addr_at` would alias element 0
    #[test]
    fn byte_buffer_slots_keep_the_runtime_stride() {
        let singleton = singleton::<BufferBytes>(24);
        let immutable = immutable::<BufferBytes>(24);
        let singleton_slot = SingletonSlot::from(&singleton);
        let immutable_slot = ImmutableSlot::from(&immutable);

        for index in 0..4 {
            let expected = index as u64 * 24;
            assert_eq!(singleton.element_byte_offset(index), expected);
            assert_eq!(immutable.element_byte_offset(index), expected);
            // the erased binding's offset is only observable through Debug
            let offset = format!("byte_offset: {expected} ");
            for binding in [
                singleton_slot.addr_at(index).erased(),
                immutable_slot.addr_at(index).erased(),
            ] {
                let binding = format!("{binding:?}");
                assert!(binding.contains(&offset), "{binding}");
            }
        }
    }

    #[test]
    #[should_panic(expected = "element index 4 out of bounds for buffer of 4 element(s)")]
    fn handle_bound_comes_from_its_own_len() {
        singleton::<Elem24>(24).element_byte_offset(4);
    }

    #[test]
    fn element_offsets_are_index_times_stride() {
        // a non-power-of-two stride, so a shift-vs-multiply mistake would show
        assert_eq!(element_byte_offset(0, 4, 24), 0);
        assert_eq!(element_byte_offset(1, 4, 24), 24);
        assert_eq!(element_byte_offset(3, 4, 24), 72);
    }

    /// not `#[should_panic]` behind `debug_assertions`: the bound must hold in
    /// release too, because robustBufferAccess does not cover BDA loads
    #[test]
    #[should_panic(expected = "element index 4 out of bounds for buffer of 4 element(s)")]
    fn one_past_the_end_panics() {
        element_byte_offset(4, 4, 24);
    }
}
