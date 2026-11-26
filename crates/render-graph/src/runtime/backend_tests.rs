//! Tests the render graph's interaction with a fake backend that records events
//! instead of calling Vulkan.
//!
//! Covers:
//!
//! - Resource preparation: extent validation before allocation, physical image
//!   allocation, resource lifetimes, and partial allocation failures.
//! - Execution validation: rejection of dropped buffers and oversized uploads.
//! - Submission callbacks: texture history advancement only after successful
//!   submission, advancement despite presentation failure,
//!   and exactly one commit per frame.
//! - Command generation: pipelines, dispatch sizes, draw arguments, push
//!   constants, and picking coordinates passed to the backend.
//! - Address resolution: current-frame, previous-frame, and singleton buffers.
//!
//! `plain_backend_tests` drives plain-data graphs against the same fake.

use super::*;
use crate::backend::{BufferAddressKind, PhysicalImage};
use std::{cell::RefCell, rc::Rc};

type Events = Rc<RefCell<Vec<String>>>;

/// The fake backend's own failure, standing in for a Vulkan/allocation error.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} failed")]
pub(super) struct FakeFailure(pub(super) &'static str);

/// The fake backend's frame error: its own failure or one of the graph's.
#[derive(Debug, thiserror::Error)]
pub(super) enum FakeFrameError {
    #[error(transparent)]
    Backend(#[from] FakeFailure),
    #[error(transparent)]
    Graph(eros::ErrorUnionAdapter<GraphFrameErrors>),
}

impl From<eros::ErrorUnion<GraphFrameErrors>> for FakeFrameError {
    fn from(error: eros::ErrorUnion<GraphFrameErrors>) -> Self {
        Self::Graph(error.adapter())
    }
}

impl FakeFrameError {
    pub(super) fn into_graph(self) -> eros::ErrorUnion<GraphFrameErrors> {
        match self {
            Self::Graph(error) => error.union(),
            Self::Backend(error) => panic!("expected a graph error, got {error:?}"),
        }
    }

    pub(super) fn into_backend(self) -> FakeFailure {
        match self {
            Self::Backend(error) => error,
            Self::Graph(error) => panic!("expected a backend error, got {error:?}"),
        }
    }
}

pub(super) fn fail_if(failed: bool, what: &'static str) -> Result<(), FakeFailure> {
    if failed {
        Err(FakeFailure(what))
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FailPoint {
    Wait,
    Submit,
    Present,
}

pub(super) struct Resource {
    id: usize,
    events: Events,
}

impl Drop for Resource {
    fn drop(&mut self) {
        self.events.borrow_mut().push(format!("drop:{}", self.id));
    }
}

pub(super) struct Fake {
    pub(super) events: Events,
    max: u32,
    allocated: usize,
    fail_allocation: Option<usize>,
    pub(super) fail: Option<FailPoint>,
    pub(super) live: bool,
    pub(super) index_buffers_live: bool,
    registered: Vec<Rc<Resource>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            events: Default::default(),
            max: 64,
            allocated: 0,
            fail_allocation: None,
            fail: None,
            live: true,
            index_buffers_live: true,
            registered: vec![],
        }
    }
}

impl BackendTypes for Fake {
    type IndirectCommand = super::tests::DrawIndexedIndirectCommand;
    type Resource = Rc<Resource>;
}

impl PreparationBackend for Fake {
    type PrepareError = FakeFailure;
    fn max_image_dimension_2d(&self) -> u32 {
        self.max
    }
    fn prepare_image(
        &mut self,
        width: u32,
        height: u32,
        format: GraphFormat,
    ) -> Result<(PhysicalImage, Self::Resource), FakeFailure> {
        let id = self.allocated;
        self.events
            .borrow_mut()
            .push(format!("allocate:{id}:{width}:{height}:{format:?}"));
        fail_if(self.fail_allocation == Some(id), "allocation")?;
        self.allocated += 1;
        let resource = Rc::new(Resource {
            id,
            events: self.events.clone(),
        });
        self.registered.push(resource.clone());
        self.events
            .borrow_mut()
            .extend([format!("clear:{id}"), format!("alias:{id}")]);

        Ok((
            PhysicalImage {
                storage: BindlessHandle::from_raw(id as u64 + 10),
                sampled: BindlessHandle::from_raw(id as u64 + 20),
            },
            resource,
        ))
    }
}

impl BindingLookup for Fake {
    fn buffer_address(&self, kind: BufferAddressKind, index: usize) -> u64 {
        self.events
            .borrow_mut()
            .push(format!("address:{kind:?}:{index}"));
        (match kind {
            BufferAddressKind::Current => 1000,
            BufferAddressKind::Previous => 2000,
            BufferAddressKind::Singleton => 3000,
        }) + index as u64 * 100
    }
}

impl FrameLookup for Fake {
    fn uniform_live(&self, _: usize) -> bool {
        self.live
    }

    fn storage_live(&self, _: usize) -> bool {
        self.live
    }

    fn singleton_live(&self, _: usize) -> bool {
        self.live
    }

    fn index_buffer_live(&self, _: usize) -> bool {
        self.index_buffers_live
    }

    fn index_count(&self, _: usize) -> u32 {
        12
    }
}

struct Frame<'a>(&'a Fake);

impl FrameBackend for Frame<'_> {
    type Backend = Fake;
    type Error = FakeFrameError;

    fn lookup(&self) -> &dyn FrameLookup {
        self.0
    }

    fn submit(
        self,
        batch: crate::commands::CommandBatch,
        on_submitted: impl FnOnce(),
    ) -> Result<(), FakeFrameError> {
        let event = |name: &str| self.0.events.borrow_mut().push(name.to_owned());
        event("wait");
        fail_if(self.0.fail == Some(FailPoint::Wait), "wait")?;
        batch.visit_writes(|uniform, index, bytes| {
            event(&format!("write:{uniform}:{index}:{}", bytes.len()))
        });

        for (pipeline, groups, push) in batch.dispatches() {
            event(&format!(
                "compute:{pipeline}:{groups:?}:{}",
                push.as_ref().map_or(0, |push| push.as_slice().len())
            ));
        }

        for draw in batch.draws() {
            let call = match draw.draw_call() {
                DrawCallConfig::VertexCount(count) => format!("vertex:{count}"),
                DrawCallConfig::Indexed {
                    index_buffer,
                    first_index,
                    index_count,
                } => format!("indexed:{index_buffer}:{first_index}:{index_count}"),
                DrawCallConfig::IndexedIndirect {
                    index_buffer,
                    request,
                } => format!(
                    "indirect:{index_buffer}:{}:{}:{}:{}:{}",
                    request.buffer(),
                    request.offset(),
                    request.draw_count(),
                    request.stride(),
                    request.alignment()
                ),
            };
            event(&format!(
                "draw:{}:{call}:{:?}",
                draw.pipeline_index(),
                draw.push_constants().map(|push| push.as_slice())
            ));
        }

        if let Some(picking) = batch.picking() {
            event(&format!(
                "picking:{}:{:?}",
                picking.pipeline_index(),
                picking.position()
            ));
        }

        event("submit");
        fail_if(self.0.fail == Some(FailPoint::Submit), "submit")?;
        on_submitted();
        event("commit");
        event("present");
        fail_if(self.0.fail == Some(FailPoint::Present), "present")?;

        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Bindings {
    previous: SampledTexBinding,
    next: StorageTexBinding,
}

impl GraphBindingSet for Bindings {
    fn visit(&self, visit: &mut dyn FnMut(GraphBinding)) {
        visit(GraphBinding::SampledTex(self.previous));
        visit(GraphBinding::StorageTex(self.next));
    }
}

#[repr(C)]
struct Params([u64; 2]);

impl GPUWrite for Params {}

impl GraphShaderParams for Params {
    type Data = ();
    type Bindings = Bindings;
    type Input = Bindings;

    fn input(_: &(), bindings: &Bindings) -> Bindings {
        *bindings
    }

    fn assemble_input(input: &Bindings, resolver: &BindingResolver<'_>) -> Self {
        Self([
            resolver.sampled_tex(input.previous).to_raw(),
            resolver.storage_tex(input.next).to_raw(),
        ])
    }
}

fn graph(extent: u32) -> RenderGraph<ComputeNode<Params>> {
    let mut resources = ResourcePlanner::new();
    let tex = resources.texture("history", extent, extent, GraphFormat::R32Float);
    RenderGraph::new(
        resources,
        ComputeNode {
            pipeline_index: 3,
            uniform: UniformSlot::from_backend(2),
            group_count: [2, 3, 1],
            bindings: Bindings {
                previous: tex.read(),
                next: tex.write(),
            },
            push: (),
        },
    )
    .unwrap()
}

#[test]
fn backend_prepare_extent_before_allocation() {
    let mut backend = Fake::default();
    let Err(error) = graph(65).prepare(&mut backend) else {
        panic!("an oversized texture was prepared");
    };
    assert_eq!(
        error.downcast_inner_ref::<crate::error::TextureExtentsExceedDevice>(),
        Some(&crate::error::TextureExtentsExceedDevice {
            max: 64,
            textures: vec![crate::error::OversizedTexture {
                texture: "history".into(),
                width: 65,
                height: 65,
            }],
        })
    );
    assert!(backend.events.borrow().is_empty());
}

#[test]
fn backend_prepare_physical_images() {
    let mut backend = Fake::default();
    let prepared = graph(8).prepare(&mut backend).unwrap();
    assert_eq!(backend.allocated, 2);
    assert_eq!(prepared.phys[0].images.len(), 2);
    assert_eq!(prepared.phys[0].images[1].sampled.to_raw(), 21);
    assert_eq!(
        *backend.events.borrow(),
        [
            "allocate:0:8:8:R32Float",
            "clear:0",
            "alias:0",
            "allocate:1:8:8:R32Float",
            "clear:1",
            "alias:1"
        ]
    );
}

#[test]
fn backend_prepared_resources_kept_alive() {
    let mut backend = Fake::default();
    let prepared = graph(8).prepare(&mut backend).unwrap();
    backend.registered.clear();
    assert!(
        !backend
            .events
            .borrow()
            .iter()
            .any(|e| e.starts_with("drop:"))
    );
    drop(prepared);
    assert_eq!(
        backend
            .events
            .borrow()
            .iter()
            .filter(|e| e.starts_with("drop:"))
            .count(),
        2
    );
}

#[test]
fn backend_partial_prepare_failure() {
    let mut backend = Fake {
        fail_allocation: Some(1),
        ..Default::default()
    };
    let Err(error) = graph(8).prepare(&mut backend) else {
        panic!("a failed allocation was prepared");
    };
    assert_eq!(
        error.downcast_inner_ref::<FakeFailure>(),
        Some(&FakeFailure("allocation"))
    );
    let report = format!("{error:#?}");
    assert!(report.contains("texture history image 1"), "{report}");
    assert_eq!(backend.registered.len(), 1);
    assert!(
        !backend
            .events
            .borrow()
            .iter()
            .any(|e| e.starts_with("drop:"))
    );
    backend.registered.clear();
    assert!(backend.events.borrow().contains(&"drop:0".to_owned()));
}

#[test]
fn backend_dropped_buffer_rejected() {
    let mut backend = Fake::default();
    let mut prepared = graph(8).prepare(&mut backend).unwrap();
    backend.live = false;
    backend.events.borrow_mut().clear();
    let error = prepared
        .execute(Frame(&backend), &())
        .unwrap_err()
        .into_graph();
    assert!(
        error.is_inner::<crate::error::UniformBufferDropped>(),
        "{error}"
    );
    assert!(error.to_string().contains("dropped"));
    assert!(backend.events.borrow().is_empty());
}

/// The backend's index count is authoritative at execution: a buffer that
/// shrank since the slot was minted fails planning instead of over-reading.
#[test]
fn backend_index_range_is_checked_against_the_live_index_count() {
    let mut backend = Fake::default();
    let node = draw_index_range(
        GraphicsPipelineKey::<NoPush>::new(3),
        IndexBufferSlot::from_backend(7, 24),
        UniformSlot::<Plain>::from_backend(3),
        6,
        12,
        (),
    );
    let mut prepared = RenderGraph::new(ResourcePlanner::new(), node)
        .unwrap()
        .prepare(&mut backend)
        .unwrap();

    let error = prepared
        .execute(Frame(&backend), &9)
        .unwrap_err()
        .into_graph();
    assert_eq!(
        error.downcast_inner_ref::<crate::error::IndexRangeOutOfBounds>(),
        Some(&crate::error::IndexRangeOutOfBounds {
            index_buffer: 7,
            first_index: 6,
            index_count: 12,
            whole: 12,
        })
    );
    assert!(error.to_string().contains("out of bounds"), "{error}");
    assert!(backend.events.borrow().is_empty(), "nothing submitted");
}

#[test]
fn backend_dropped_index_buffer_rejected() {
    let mut backend = Fake::default();
    let node = draw_indexed(
        GraphicsPipelineKey::<NoPush>::new(3),
        IndexBufferSlot::from_backend(7, 12),
        UniformSlot::<Plain>::from_backend(3),
        (),
    );
    let mut prepared = RenderGraph::new(ResourcePlanner::new(), node)
        .unwrap()
        .prepare(&mut backend)
        .unwrap();
    backend.index_buffers_live = false;

    let error = prepared
        .execute(Frame(&backend), &9)
        .unwrap_err()
        .into_graph();
    assert_eq!(
        error.downcast_inner_ref::<crate::error::BufferDropped>(),
        Some(&crate::error::BufferDropped {
            name: "buf.Index.7".to_string(),
            kind: "Index",
            slot: 7,
        })
    );
    assert!(error.to_string().contains("dropped"), "{error}");
    assert!(backend.events.borrow().is_empty());
}

#[test]
fn backend_upload_capacity_rejected() {
    let mut backend = Fake::default();
    let mut prepared = RenderGraph::new(
        ResourcePlanner::new(),
        upload(CpuUpdatedSlot::<u32>::from_backend(0, 1)),
    )
    .unwrap()
    .prepare(&mut backend)
    .unwrap();
    let error = prepared
        .execute(Frame(&backend), &vec![1, 2])
        .unwrap_err()
        .into_graph();
    assert!(
        error.is_inner::<crate::error::UploadExceedsCapacity>(),
        "{error}"
    );
    assert!(error.to_string().contains("capacity"));
    assert!(backend.events.borrow().is_empty());
}

#[test]
fn backend_cursor_unchanged_on_submission_failure() {
    for (fail, what) in [(FailPoint::Wait, "wait"), (FailPoint::Submit, "submit")] {
        let mut backend = Fake {
            fail: Some(fail),
            ..Default::default()
        };
        let mut prepared = graph(8).prepare(&mut backend).unwrap();
        let before = prepared.tex[0].cursor;
        let error = prepared.execute(Frame(&backend), &()).unwrap_err();
        assert_eq!(error.into_backend(), FakeFailure(what));
        assert_eq!(prepared.tex[0].cursor, before);
    }
}

#[test]
fn backend_cursor_advances_despite_presentation_failure() {
    let mut backend = Fake {
        fail: Some(FailPoint::Present),
        ..Default::default()
    };
    let mut prepared = graph(8).prepare(&mut backend).unwrap();
    let before = prepared.tex[0].cursor;
    let error = prepared.execute(Frame(&backend), &()).unwrap_err();
    assert_eq!(error.into_backend(), FakeFailure("present"));
    assert_ne!(prepared.tex[0].cursor, before);
}

#[repr(C)]
struct Plain(u32);

impl GPUWrite for Plain {}

impl PushConstantBlock for Plain {}

impl GraphShaderParams for Plain {
    type Data = u32;
    type Bindings = ();
    type Input = Plain;

    fn input(data: &u32, _: &()) -> Plain {
        Self(*data)
    }

    fn assemble_input(input: &Plain, _: &BindingResolver<'_>) -> Self {
        Self(input.0)
    }
}

impl GraphBindingSet for Plain {
    fn visit(&self, _: &mut dyn FnMut(GraphBinding)) {}
}

#[derive(Clone, Copy)]
struct Cursor;

impl PickingCursor for Cursor {
    fn position(&self) -> [f32; 2] {
        [12.5, 7.0]
    }
}

#[test]
fn backend_command_plan() {
    let mut backend = Fake::default();
    let nodes = (
        dispatch(
            ComputePipelineKey::<NoPush>::new(1),
            UniformSlot::<Plain>::from_backend(1),
            [4, 2, 1],
        ),
        draw_vertex_count(
            GraphicsPipelineKey::<PushBlock<Plain>>::new(2),
            UniformSlot::<Plain>::from_backend(2),
            3,
            (),
        )
        .with_push_constant(Plain(0x01010101)),
        draw_indexed(
            GraphicsPipelineKey::<NoPush>::new(3),
            IndexBufferSlot::from_backend(7, 12),
            UniformSlot::<Plain>::from_backend(3),
            (),
        ),
        draw_index_range(
            GraphicsPipelineKey::<NoPush>::new(3),
            IndexBufferSlot::from_backend(7, 12),
            UniformSlot::<Plain>::from_backend(3),
            6,
            6,
            (),
        ),
        draw_indexed_indirect(
            GraphicsIndirectPipelineKey::<NoPush>::new(4),
            IndexBufferSlot::from_backend(8, 12),
            UniformSlot::<Plain>::from_backend(4),
            ImmutableSlot::<super::tests::DrawIndexedIndirectCommand>::from_backend(5, 3),
            1,
            2,
            (),
        ),
        picking::<Cursor>(PickingPipelineKey::new(6)),
    );
    let mut prepared = RenderGraph::new(ResourcePlanner::new(), nodes)
        .unwrap()
        .prepare(&mut backend)
        .unwrap();
    prepared
        .execute(Frame(&backend), &(7, 8, 9, 9, 10, Cursor))
        .unwrap();
    let events = backend.events.borrow();
    for expected in [
        "compute:1:[4, 2, 1]:0",
        "draw:2:vertex:3:Some([1, 1, 1, 1])",
        "draw:3:indexed:7:0:12:None",
        "draw:3:indexed:7:6:6:None",
        "draw:4:indirect:8:5:20:2:20:4:None",
        "picking:6:[12.5, 7.0]",
    ] {
        assert!(
            events.iter().any(|event| event == expected),
            "missing {expected}: {events:?}"
        );
    }
}

#[derive(Clone, Copy)]
struct Addresses;

impl GraphBindingSet for Addresses {
    fn visit(&self, visit: &mut dyn FnMut(GraphBinding)) {
        visit(GraphBinding::Buffer(
            GpuUpdatedSlot::<u32>::from_backend(2, 4).current().erased(),
        ));
        visit(GraphBinding::Buffer(
            GpuUpdatedSlot::<u32>::from_backend(2, 4)
                .previous()
                .erased(),
        ));
        visit(GraphBinding::Buffer(
            SingletonSlot::<u32>::from_backend(3, 4).addr_at(2).erased(),
        ));
    }
}

struct AddressParams;

impl GPUWrite for AddressParams {}

impl GraphShaderParams for AddressParams {
    type Data = ();
    type Bindings = Addresses;
    type Input = Addresses;

    fn input(_: &(), bindings: &Addresses) -> Addresses {
        *bindings
    }

    fn assemble_input(_: &Addresses, resolver: &BindingResolver<'_>) -> Self {
        assert_eq!(
            resolver
                .buf(GpuUpdatedSlot::<u32>::from_backend(2, 4).current())
                .to_raw(),
            1200
        );
        assert_eq!(
            resolver
                .read_buf(GpuUpdatedSlot::<u32>::from_backend(2, 4).previous())
                .to_raw(),
            2200
        );
        assert_eq!(
            resolver
                .immutable_buf(SingletonSlot::<u32>::from_backend(3, 4).addr_at(2))
                .to_raw(),
            3308
        );

        Self
    }
}

#[test]
fn backend_current_previous_addresses() {
    let mut backend = Fake::default();
    let node = ComputeNode {
        pipeline_index: 1,
        uniform: UniformSlot::<AddressParams>::from_backend(1),
        group_count: [1; 3],
        bindings: Addresses,
        push: (),
    };
    let mut prepared = RenderGraph::new(ResourcePlanner::new(), node)
        .unwrap()
        .prepare(&mut backend)
        .unwrap();
    prepared.execute(Frame(&backend), &()).unwrap();
    let events = backend.events.borrow();
    for expected in [
        "address:Current:2",
        "address:Previous:2",
        "address:Singleton:3",
    ] {
        assert!(events.iter().any(|event| event == expected));
    }
}

#[test]
fn backend_commit_once() {
    let mut backend = Fake::default();
    let mut prepared = graph(8).prepare(&mut backend).unwrap();
    for expected in [1, 0, 1] {
        prepared.execute(Frame(&backend), &()).unwrap();
        assert_eq!(prepared.tex[0].cursor, expected);
    }
}

#[test]
fn backend_dynamic_draw_plan() {
    let mut backend = Fake::default();
    let nodes = vec![
        DynDrawNode::indexed(
            GraphicsPipelineKey::<NoPush>::new(3),
            IndexBufferSlot::from_backend(7, 12),
            UniformSlot::<()>::from_backend(3),
            192,
        ),
        DynDrawNode::vertex_count(
            GraphicsPipelineKey::<NoPush>::new(4),
            UniformSlot::<()>::from_backend(4),
            16,
            6,
        ),
    ];
    let mut prepared = RenderGraph::new(ResourcePlanner::new(), nodes)
        .unwrap()
        .prepare(&mut backend)
        .unwrap();

    let short = prepared.execute(Frame(&backend), &vec![vec![0u8; 100], vec![0u8; 16]]);
    assert!(
        short
            .unwrap_err()
            .into_graph()
            .to_string()
            .contains("received 100 bytes")
    );
    let missing = prepared.execute(Frame(&backend), &vec![vec![0u8; 192]]);
    assert!(
        missing
            .unwrap_err()
            .into_graph()
            .to_string()
            .contains("2 nodes received 1")
    );
    assert!(backend.events.borrow().is_empty(), "nothing submitted");

    prepared
        .execute(Frame(&backend), &vec![vec![0u8; 192], vec![0u8; 16]])
        .unwrap();
    let events = backend.events.borrow();
    for expected in [
        "write:true:3:192",
        "write:true:4:16",
        "draw:3:indexed:7:0:12:None",
        "draw:4:vertex:6:None",
    ] {
        assert!(
            events.iter().any(|event| event == expected),
            "missing {expected}: {events:?}"
        );
    }
}
