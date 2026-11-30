//! Partial-failure cleanup for the pipeline and descriptor builders, checked
//! against a stub `ash::Device` that fails a chosen Vulkan command and records
//! which created objects are still alive.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{CString, c_void};

use ash::vk;
use ash::vk::Handle as _;

use super::descriptor_heap::DescriptorHeap;
use super::{
    ComputeShaderPipelineLayout, RasterState, ShaderPipelineLayout, VkCreate as _,
    create_compute_vk_pipeline, create_graphics_pipeline, destroy_created_pipelines,
};
use crate::shaders::json::{ReflectedDescriptorSetLayout, ReflectedPipelineLayout};
use crate::shaders::runtime::PrecompiledShader;

const INJECTED_ERROR: vk::Result = vk::Result::ERROR_OUT_OF_DEVICE_MEMORY;

#[derive(Default)]
struct StubVulkan {
    next_handle: u64,
    /// created handle -> the command that created it
    live: BTreeMap<u64, &'static str>,
    /// handles destroyed that were never created or already destroyed
    invalid_destroys: Vec<u64>,
    /// (command, remaining calls before it fails)
    planned_failure: Option<(&'static str, usize)>,
}

impl StubVulkan {
    fn should_fail(&mut self, command: &'static str) -> bool {
        let Some((planned_command, remaining)) = &mut self.planned_failure else {
            return false;
        };
        if *planned_command != command {
            return false;
        }

        if *remaining == 0 {
            self.planned_failure = None;
            return true;
        }

        *remaining -= 1;
        false
    }

    fn create(&mut self, command: &'static str) -> Result<u64, vk::Result> {
        if self.should_fail(command) {
            return Err(INJECTED_ERROR);
        }

        self.next_handle += 1;
        self.live.insert(self.next_handle, command);

        Ok(self.next_handle)
    }

    fn destroy(&mut self, handle: u64) {
        if handle == 0 {
            return;
        }

        if self.live.remove(&handle).is_none() {
            self.invalid_destroys.push(handle);
        }
    }
}

thread_local! {
    static STUB: RefCell<StubVulkan> = RefCell::default();
}

/// Resets the thread-local stub, since tests can share a thread (`--test-threads=1`).
fn stub_device() -> ash::Device {
    STUB.with_borrow_mut(|stub| *stub = StubVulkan::default());

    unsafe { ash::Device::load_with(stub_proc_addr, vk::Device::null()) }
}

/// Makes `command` return [`INJECTED_ERROR`] after `skipped_calls` calls succeed.
fn fail_call(command: &'static str, skipped_calls: usize) {
    STUB.with_borrow_mut(|stub| stub.planned_failure = Some((command, skipped_calls)));
}

fn live_objects() -> Vec<&'static str> {
    STUB.with_borrow(|stub| stub.live.values().copied().collect())
}

fn assert_no_invalid_destroys() {
    let invalid_destroys = STUB.with_borrow(|stub| stub.invalid_destroys.clone());
    assert!(
        invalid_destroys.is_empty(),
        "destroyed handles that were not live: {invalid_destroys:?}"
    );
}

fn create_handle(command: &'static str) -> Result<u64, vk::Result> {
    STUB.with_borrow_mut(|stub| stub.create(command))
}

fn destroy_handle(handle: u64) {
    STUB.with_borrow_mut(|stub| stub.destroy(handle));
}

unsafe fn write_created<T: vk::Handle>(command: &'static str, out: *mut T) -> vk::Result {
    match create_handle(command) {
        Ok(handle) => {
            unsafe { out.write(T::from_raw(handle)) };
            vk::Result::SUCCESS
        }
        Err(err) => err,
    }
}

/// Batch pipeline creation writes a handle for every slot, null on failure.
unsafe fn write_created_pipelines(
    command: &'static str,
    count: u32,
    out: *mut vk::Pipeline,
) -> vk::Result {
    let mut result = vk::Result::SUCCESS;
    for i in 0..count as usize {
        let pipeline = match create_handle(command) {
            Ok(handle) => vk::Pipeline::from_raw(handle),
            Err(err) => {
                result = err;
                vk::Pipeline::null()
            }
        };
        unsafe { out.add(i).write(pipeline) };
    }

    result
}

unsafe extern "system" fn create_descriptor_set_layout(
    _device: vk::Device,
    _create_info: *const vk::DescriptorSetLayoutCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::DescriptorSetLayout,
) -> vk::Result {
    unsafe { write_created("vkCreateDescriptorSetLayout", out) }
}

unsafe extern "system" fn destroy_descriptor_set_layout(
    _device: vk::Device,
    layout: vk::DescriptorSetLayout,
    _allocator: *const vk::AllocationCallbacks<'_>,
) {
    destroy_handle(layout.as_raw());
}

unsafe extern "system" fn create_pipeline_layout(
    _device: vk::Device,
    _create_info: *const vk::PipelineLayoutCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::PipelineLayout,
) -> vk::Result {
    unsafe { write_created("vkCreatePipelineLayout", out) }
}

unsafe extern "system" fn destroy_pipeline_layout(
    _device: vk::Device,
    layout: vk::PipelineLayout,
    _allocator: *const vk::AllocationCallbacks<'_>,
) {
    destroy_handle(layout.as_raw());
}

unsafe extern "system" fn create_descriptor_pool(
    _device: vk::Device,
    _create_info: *const vk::DescriptorPoolCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::DescriptorPool,
) -> vk::Result {
    unsafe { write_created("vkCreateDescriptorPool", out) }
}

unsafe extern "system" fn destroy_descriptor_pool(
    _device: vk::Device,
    pool: vk::DescriptorPool,
    _allocator: *const vk::AllocationCallbacks<'_>,
) {
    destroy_handle(pool.as_raw());
}

/// Descriptor sets are pool-owned and freed with the pool, so they are not
/// tracked as live.
unsafe extern "system" fn allocate_descriptor_sets(
    _device: vk::Device,
    allocate_info: *const vk::DescriptorSetAllocateInfo<'_>,
    out: *mut vk::DescriptorSet,
) -> vk::Result {
    let failed = STUB.with_borrow_mut(|stub| stub.should_fail("vkAllocateDescriptorSets"));
    if failed {
        return INJECTED_ERROR;
    }

    let count = unsafe { (*allocate_info).descriptor_set_count };
    for i in 0..count as usize {
        unsafe {
            out.add(i)
                .write(vk::DescriptorSet::from_raw(u64::MAX - i as u64))
        };
    }

    vk::Result::SUCCESS
}

unsafe extern "system" fn create_shader_module(
    _device: vk::Device,
    _create_info: *const vk::ShaderModuleCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::ShaderModule,
) -> vk::Result {
    unsafe { write_created("vkCreateShaderModule", out) }
}

unsafe extern "system" fn destroy_shader_module(
    _device: vk::Device,
    module: vk::ShaderModule,
    _allocator: *const vk::AllocationCallbacks<'_>,
) {
    destroy_handle(module.as_raw());
}

unsafe extern "system" fn create_graphics_pipelines(
    _device: vk::Device,
    _cache: vk::PipelineCache,
    create_info_count: u32,
    _create_infos: *const vk::GraphicsPipelineCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Pipeline,
) -> vk::Result {
    unsafe { write_created_pipelines("vkCreateGraphicsPipelines", create_info_count, out) }
}

unsafe extern "system" fn create_compute_pipelines(
    _device: vk::Device,
    _cache: vk::PipelineCache,
    create_info_count: u32,
    _create_infos: *const vk::ComputePipelineCreateInfo<'_>,
    _allocator: *const vk::AllocationCallbacks<'_>,
    out: *mut vk::Pipeline,
) -> vk::Result {
    unsafe { write_created_pipelines("vkCreateComputePipelines", create_info_count, out) }
}

unsafe extern "system" fn destroy_pipeline(
    _device: vk::Device,
    pipeline: vk::Pipeline,
    _allocator: *const vk::AllocationCallbacks<'_>,
) {
    destroy_handle(pipeline.as_raw());
}

/// Commands not listed here keep ash's "Unable to load" panic stub.
fn stub_proc_addr(name: &std::ffi::CStr) -> *const c_void {
    match name.to_bytes() {
        b"vkCreateDescriptorSetLayout" => create_descriptor_set_layout as *const c_void,
        b"vkDestroyDescriptorSetLayout" => destroy_descriptor_set_layout as *const c_void,
        b"vkCreatePipelineLayout" => create_pipeline_layout as *const c_void,
        b"vkDestroyPipelineLayout" => destroy_pipeline_layout as *const c_void,
        b"vkCreateDescriptorPool" => create_descriptor_pool as *const c_void,
        b"vkDestroyDescriptorPool" => destroy_descriptor_pool as *const c_void,
        b"vkAllocateDescriptorSets" => allocate_descriptor_sets as *const c_void,
        b"vkCreateShaderModule" => create_shader_module as *const c_void,
        b"vkDestroyShaderModule" => destroy_shader_module as *const c_void,
        b"vkCreateGraphicsPipelines" => create_graphics_pipelines as *const c_void,
        b"vkCreateComputePipelines" => create_compute_pipelines as *const c_void,
        b"vkDestroyPipeline" => destroy_pipeline as *const c_void,
        _ => std::ptr::null(),
    }
}

/// Two reflected sets followed by the bindless heap at set 2.
fn reflected_layout_with_heap() -> ReflectedPipelineLayout {
    let empty_set = ReflectedDescriptorSetLayout {
        binding_ranges: vec![],
    };

    ReflectedPipelineLayout {
        descriptor_set_layouts: vec![empty_set.clone(), empty_set],
        push_constant_ranges: vec![],
        bindless_heap_set: Some(2),
    }
}

fn empty_shader() -> PrecompiledShader {
    PrecompiledShader {
        entry_point_name: CString::new("main").unwrap(),
        spv_bytes: vec![],
    }
}

fn graphics_layout() -> ShaderPipelineLayout {
    ShaderPipelineLayout {
        vertex_shader: empty_shader(),
        fragment_shader: empty_shader(),
        pipeline_layout: vk::PipelineLayout::null(),
        descriptor_set_layouts: vec![],
        bindless_heap_set: None,
        push_constant_range: None,
    }
}

fn compute_layout() -> ComputeShaderPipelineLayout {
    ComputeShaderPipelineLayout {
        compute_shader: empty_shader(),
        pipeline_layout: vk::PipelineLayout::null(),
        descriptor_set_layouts: vec![],
        bindless_heap_set: None,
        push_constant_range: None,
    }
}

fn create_graphics(device: &ash::Device) -> anyhow::Result<vk::Pipeline> {
    create_graphics_pipeline(
        device,
        vk::Format::B8G8R8A8_SRGB,
        None,
        vk::SampleCountFlags::TYPE_1,
        &graphics_layout(),
        &RasterState::default(),
    )
}

fn create_bindless_heap_layout(device: &ash::Device) -> vk::DescriptorSetLayout {
    let create_info = vk::DescriptorSetLayoutCreateInfo::default();

    unsafe { device.create_descriptor_set_layout(&create_info, None) }.unwrap()
}

#[test]
fn vk_create_destroys_earlier_set_layouts_when_a_later_one_fails() {
    let device = stub_device();
    fail_call("vkCreateDescriptorSetLayout", 1);

    let result =
        unsafe { reflected_layout_with_heap().vk_create(&device, vk::DescriptorSetLayout::null()) };

    let err = result.unwrap_err();
    assert_eq!(err.downcast::<vk::Result>().unwrap(), INJECTED_ERROR);
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn vk_create_keeps_the_borrowed_heap_layout_when_the_pipeline_layout_fails() {
    let device = stub_device();
    let heap_layout = create_bindless_heap_layout(&device);
    fail_call("vkCreatePipelineLayout", 0);

    let result = unsafe { reflected_layout_with_heap().vk_create(&device, heap_layout) };

    assert!(result.is_err());
    // only the borrowed heap layout survives
    assert_eq!(live_objects(), ["vkCreateDescriptorSetLayout"]);
    assert_no_invalid_destroys();
}

#[test]
fn vk_create_hands_every_created_layout_to_the_caller() {
    let device = stub_device();
    let heap_layout = create_bindless_heap_layout(&device);

    let (pipeline_layout, set_layouts) =
        unsafe { reflected_layout_with_heap().vk_create(&device, heap_layout) }.unwrap();

    assert_ne!(pipeline_layout, vk::PipelineLayout::null());
    assert_eq!(
        set_layouts.len(),
        2,
        "the heap layout is not owned by the pipeline"
    );
    assert_eq!(
        live_objects().len(),
        4,
        "heap + two set layouts + pipeline layout"
    );
    assert_no_invalid_destroys();
}

#[test]
fn graphics_pipeline_destroys_the_vertex_module_when_the_fragment_module_fails() {
    let device = stub_device();
    fail_call("vkCreateShaderModule", 1);

    assert!(create_graphics(&device).is_err());
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn graphics_pipeline_destroys_both_modules_when_the_pipeline_fails() {
    let device = stub_device();
    fail_call("vkCreateGraphicsPipelines", 0);

    let err = create_graphics(&device).unwrap_err();

    assert!(
        format!("{err:#}").contains("failed to create graphics pipelines"),
        "{err:#}"
    );
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn graphics_pipeline_destroys_both_modules_after_success() {
    let device = stub_device();

    create_graphics(&device).unwrap();

    assert_eq!(live_objects(), ["vkCreateGraphicsPipelines"]);
    assert_no_invalid_destroys();
}

#[test]
fn compute_pipeline_destroys_its_module_when_the_pipeline_fails() {
    let device = stub_device();
    fail_call("vkCreateComputePipelines", 0);

    let err = create_compute_vk_pipeline(&device, &compute_layout()).unwrap_err();

    assert_eq!(err.downcast::<vk::Result>().unwrap(), INJECTED_ERROR);
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn compute_pipeline_destroys_its_module_after_success() {
    let device = stub_device();

    create_compute_vk_pipeline(&device, &compute_layout()).unwrap();

    assert_eq!(live_objects(), ["vkCreateComputePipelines"]);
    assert_no_invalid_destroys();
}

#[test]
fn destroy_created_pipelines_skips_null_slots() {
    let device = stub_device();
    let built = vk::Pipeline::from_raw(create_handle("vkCreateGraphicsPipelines").unwrap());

    unsafe { destroy_created_pipelines(&device, &[vk::Pipeline::null(), built]) };

    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn descriptor_heap_destroys_its_layout_when_the_pool_fails() {
    let device = stub_device();
    fail_call("vkCreateDescriptorPool", 0);

    assert!(DescriptorHeap::new(&device).is_err());
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn descriptor_heap_destroys_its_pool_and_layout_when_set_allocation_fails() {
    let device = stub_device();
    fail_call("vkAllocateDescriptorSets", 0);

    assert!(DescriptorHeap::new(&device).is_err());
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}

#[test]
fn descriptor_heap_keeps_its_objects_until_destroy() {
    let device = stub_device();

    let heap = DescriptorHeap::new(&device).unwrap();
    assert_eq!(
        live_objects(),
        ["vkCreateDescriptorSetLayout", "vkCreateDescriptorPool"]
    );

    heap.destroy(&device);
    assert_eq!(live_objects(), Vec::<&str>::new());
    assert_no_invalid_destroys();
}
