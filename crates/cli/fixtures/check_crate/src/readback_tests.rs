use crate::generated::readback_compute::{ReadbackOutput, ReadbackTag};
use crate::generated::{std140_vec3_padding, std430_vec3_padding, vertex_pulling_float3};
use crate::renderer::gpu_read::{GPURead, GpuByteLengthMismatch, InvalidGpuEnumTag};

/// `float3 a; float b; float3 c; float d;` with a distinct value in every
/// 4-byte slot, so a decoder that reads a neighbouring slot gets a wrong value.
fn packed_vec3_bytes() -> Vec<u8> {
    [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect()
}

#[test]
fn packed_vec3_fields_decode_from_their_own_twelve_bytes() {
    let bytes = packed_vec3_bytes();

    let std430 = std430_vec3_padding::Vec3Data::read_gpu(&bytes).unwrap();
    assert_eq!(std430.a, glam::vec3(1.0, 2.0, 3.0));
    assert_eq!(std430.b, 4.0);
    assert_eq!(std430.c, glam::vec3(5.0, 6.0, 7.0));
    assert_eq!(std430.d, 8.0);

    let std140 = std140_vec3_padding::Vec3Data::read_gpu(&bytes).unwrap();
    assert_eq!(std140.a, glam::vec3(1.0, 2.0, 3.0));
    assert_eq!(std140.b, 4.0);
    assert_eq!(std140.c, glam::vec3(5.0, 6.0, 7.0));
    assert_eq!(std140.d, 8.0);
}

#[test]
fn packed_vec3_readback_rejects_wrong_lengths() {
    assert_eq!(std430_vec3_padding::Vec3Data::GPU_SIZE, 32);
    assert_eq!(std140_vec3_padding::Vec3Data::GPU_SIZE, 32);
    let mut bytes = packed_vec3_bytes();
    bytes.push(0);
    for length in [0, 12, 31, 33] {
        assert!(std430_vec3_padding::Vec3Data::read_gpu(&bytes[..length]).is_err());
        assert!(std140_vec3_padding::Vec3Data::read_gpu(&bytes[..length]).is_err());
    }
}

fn output_bytes() -> Vec<u8> {
    let mut bytes = vec![0xab; 160];
    bytes[0..4].copy_from_slice(&42u32.to_le_bytes());
    for (offset, values) in [(16, [1.0f32, 2.0, 3.0, 4.0]), (32, [5.0, 6.0, 0.0, 0.0])] {
        for (index, value) in values.into_iter().enumerate() {
            bytes[offset + index * 4..offset + index * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    bytes[40..44].copy_from_slice(&99u32.to_le_bytes());
    bytes[48..52].copy_from_slice(&7u32.to_le_bytes());
    for index in 0..16 {
        bytes[64 + index * 4..68 + index * 4].copy_from_slice(&(index as f32 + 1.0).to_le_bytes());
    }
    for index in 0..8 {
        bytes[128 + index * 4..132 + index * 4]
            .copy_from_slice(&(100u32 + index as u32).to_le_bytes());
    }

    bytes
}

#[test]
fn reflected_readback_decodes_fields_and_initializes_padding() {
    assert_eq!(ReadbackOutput::GPU_SIZE, 160);
    let output = ReadbackOutput::read_gpu(&output_bytes()).unwrap();
    assert_eq!(output.marker, 42);
    assert_eq!(output.vector, glam::vec4(1.0, 2.0, 3.0, 4.0));
    assert_eq!(output.nested.xy, glam::vec2(5.0, 6.0));
    assert_eq!(output.nested.id, 99);
    assert_eq!(output.tag, ReadbackTag::Done);
    assert_eq!(output.transform.x_axis, glam::vec4(1.0, 2.0, 3.0, 4.0));
    assert_eq!(output.transform.y_axis, glam::vec4(5.0, 6.0, 7.0, 8.0));
    assert_eq!(output.transform.w_axis, glam::vec4(13.0, 14.0, 15.0, 16.0));
    assert_eq!(output.values[0], glam::uvec4(100, 101, 102, 103));
    assert_eq!(output.values[1], glam::uvec4(104, 105, 106, 107));
    assert_eq!(output._padding_0, [0; 12]);
    assert_eq!(output._padding_1, [0; 12]);
    assert_eq!(output.nested._padding_0, [0; 4]);
}

#[test]
fn reflected_readback_rejects_wrong_lengths_and_unknown_tags() {
    let mut bytes = output_bytes();
    for length in [0, ReadbackOutput::GPU_SIZE - 1] {
        assert!(ReadbackOutput::read_gpu(&bytes[..length]).is_err());
    }
    bytes.push(0);
    assert!(ReadbackOutput::read_gpu(&bytes).is_err());
    bytes.pop();
    let Ok(mismatch) = ReadbackOutput::read_gpu(&bytes[..12])
        .unwrap_err()
        .narrow::<GpuByteLengthMismatch, _>()
    else {
        panic!("a short readback must report a byte length mismatch");
    };
    assert_eq!(mismatch.type_name, "ReadbackOutput");
    assert_eq!((mismatch.expected, mismatch.actual), (160, 12));

    bytes[48..52].copy_from_slice(&999u32.to_le_bytes());
    let error = ReadbackOutput::read_gpu(&bytes).unwrap_err();
    let message = error.to_string();
    assert!(message.contains("ReadbackTag"), "{message}");
    assert!(message.contains("999"), "{message}");
    let Ok(invalid_tag) = error.narrow::<InvalidGpuEnumTag, _>() else {
        panic!("an unknown discriminant must report an invalid enum tag");
    };
    assert_eq!(invalid_tag.type_name, "ReadbackTag");
    assert_eq!(invalid_tag.tag, 999);
}

/// `[1.0, 2.0, ..., 8.0]` as std430 bytes, one distinct value per 4-byte slot.
fn counting_floats(count: usize) -> Vec<u8> {
    (1..=count)
        .flat_map(|value| (value as f32).to_le_bytes())
        .collect()
}

/// Vertex-pulling pointees with a float3 first member: a second float3 or a
/// float4 aligns to 16, while a lone float tail-packs at 12.
#[test]
fn float3_vertex_pointees_decode_at_their_std430_offsets() {
    use vertex_pulling_float3::{PairVertex, TailVertex, WideVertex};

    assert_eq!(PairVertex::GPU_SIZE, 32);
    let pair = PairVertex::read_gpu(&counting_floats(8)).unwrap();
    assert_eq!(pair.position, glam::vec3(1.0, 2.0, 3.0));
    assert_eq!(pair.color, glam::vec3(5.0, 6.0, 7.0));

    assert_eq!(TailVertex::GPU_SIZE, 16);
    let tail = TailVertex::read_gpu(&counting_floats(4)).unwrap();
    assert_eq!(tail.position, glam::vec3(1.0, 2.0, 3.0));
    assert_eq!(tail.scale, 4.0);

    assert_eq!(WideVertex::GPU_SIZE, 32);
    let wide = WideVertex::read_gpu(&counting_floats(8)).unwrap();
    assert_eq!(wide.position, glam::vec3(1.0, 2.0, 3.0));
    assert_eq!(wide.color, glam::vec4(5.0, 6.0, 7.0, 8.0));
}
