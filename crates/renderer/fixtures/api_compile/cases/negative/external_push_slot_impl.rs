//! Negative control: `PushSlot` is sealed. A downstream crate cannot declare
//! its own push slot, which would let it choose the push constant size that
//! generated bindings declare and debug builds of `RuntimeShader::new` check.

use mltrs_renderer::renderer::pipeline::PushSlot;

struct ExternalPush;

impl PushSlot for ExternalPush {
    const EXPECTED_PUSH_BYTES: Option<Option<u32>> = None;
}

fn main() {}
