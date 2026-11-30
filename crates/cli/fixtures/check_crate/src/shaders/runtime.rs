//! Stubs of the renderer's imported shader witnesses. Generated code only
//! names, constructs, and clones them.

use std::marker::PhantomData;

use crate::renderer::{GraphicsDrawCall, NoPush, PushSlot};

pub struct RuntimeShader<K: GraphicsDrawCall, P: PushSlot = NoPush>(PhantomData<(K, P)>);

impl<K: GraphicsDrawCall, P: PushSlot> Clone for RuntimeShader<K, P> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<K: GraphicsDrawCall, P: PushSlot> RuntimeShader<K, P> {
    pub fn new(
        _reflection_json: &str,
        _vertex_spv: &[u8],
        _fragment_spv: &[u8],
    ) -> anyhow::Result<Self> {
        Ok(Self(PhantomData))
    }
}

pub struct RuntimeComputeShader<P: PushSlot = NoPush>(PhantomData<P>);

impl<P: PushSlot> Clone for RuntimeComputeShader<P> {
    fn clone(&self) -> Self {
        Self(PhantomData)
    }
}

impl<P: PushSlot> RuntimeComputeShader<P> {
    pub fn new(_reflection_json: &str, _compute_spv: &[u8]) -> anyhow::Result<Self> {
        Ok(Self(PhantomData))
    }
}
