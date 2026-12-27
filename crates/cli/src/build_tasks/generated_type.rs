//! Field types for generated Rust shader structs, kept structured so codegen
//! passes can inspect them without parsing emitted Rust type strings.

use std::fmt;

use mltrs_slang_reflection::json::{DescriptorHandleShape, EnumTagType, PointerAccess, ScalarType};

/// The Rust name of a generated struct or enum definition.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct TypeId(String);

impl TypeId {
    pub(super) fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TypeId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scalar {
    F32,
    I32,
    U32,
    U64,
}

impl From<ScalarType> for Scalar {
    fn from(scalar_type: ScalarType) -> Self {
        match scalar_type {
            ScalarType::Float32 => Self::F32,
            ScalarType::Int32 => Self::I32,
            ScalarType::Uint32 => Self::U32,
            ScalarType::Uint64 => Self::U64,
        }
    }
}

/// The `glam` vector and matrix types emitted in generated shader structs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GlamType {
    Vec2,
    Vec3,
    Vec4,
    IVec4,
    UVec4,
    Mat4,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum GeneratedType {
    Scalar(Scalar),
    Glam(GlamType),
    /// a generated struct
    Struct(TypeId),
    /// a generated enum carrying its scalar tag type
    Enum {
        name: TypeId,
        tag: EnumTagType,
    },
    Array {
        element: Box<GeneratedType>,
        length: usize,
    },
    /// a buffer device address; reflection only permits struct pointees
    Address {
        access: PointerAccess,
        pointee: TypeId,
    },
    BindlessHandle(DescriptorHandleShape),
    /// `[u8; length]` inserted by layout generation; not a shader field
    BytePadding(usize),
}

impl GeneratedType {
    pub(super) fn struct_type(name: impl Into<String>) -> Self {
        Self::Struct(TypeId::new(name))
    }

    pub(super) fn enum_type(name: impl Into<String>, tag: EnumTagType) -> Self {
        Self::Enum {
            name: TypeId::new(name),
            tag,
        }
    }

    pub(super) fn array(element: GeneratedType, length: usize) -> Self {
        Self::Array {
            element: Box::new(element),
            length,
        }
    }

    /// The element type left after removing every array layer.
    pub(super) fn innermost_element(&self) -> &GeneratedType {
        match self {
            Self::Array { element, .. } => element.innermost_element(),
            _ => self,
        }
    }

    /// Whether this is a GPU address or bindless handle, the field types that the
    /// render graph resolves from bindings rather than copying as frame data.
    pub(super) fn is_graph_resource(&self) -> bool {
        matches!(self, Self::Address { .. } | Self::BindlessHandle(_))
    }

    /// The GPU alignment of a source field of this type. Leaf types and the
    /// 16-byte vector arrays admitted by reflection align identically in std140
    /// and std430; `Struct` carries no layout metadata and falls back to 16,
    /// while `Enum` aligns to its scalar tag width.
    pub(super) fn gpu_alignment(&self) -> usize {
        match self {
            Self::Scalar(Scalar::F32 | Scalar::I32 | Scalar::U32) => 4,
            Self::Scalar(Scalar::U64) => 8,
            Self::Glam(GlamType::Vec2) => 8,
            // vec3 has 16-byte alignment in both std140 and std430
            Self::Glam(GlamType::Vec3) => 16,
            Self::Glam(GlamType::Vec4 | GlamType::IVec4 | GlamType::UVec4 | GlamType::Mat4) => 16,
            Self::Struct(_) => 16,
            Self::Enum { tag, .. } => tag.size(),
            // std430 arrays use element alignment (and reflected arrays only
            // have 16-byte vector elements, so std140 agrees on those too)
            Self::Array { element, .. } => element.gpu_alignment(),
            // a buffer device address is a uint64; a DescriptorHandle is a uint2,
            // which aligns to 8 in std140 and std430
            Self::Address { .. } | Self::BindlessHandle(_) => 8,
            Self::BytePadding(length) => {
                panic!("[u8; {length}] padding is inserted after layout; it has no GPU alignment")
            }
        }
    }

    /// The alignment of the emitted Rust type, or None for generated structs:
    /// a struct's `#[repr(C, align(N))]` matches its GPU alignment by
    /// construction, while an enum's `#[repr]` aligns to its scalar tag width.
    pub(super) fn rust_alignment(&self) -> Option<usize> {
        let alignment = match self {
            Self::Scalar(Scalar::F32) => std::mem::align_of::<f32>(),
            Self::Scalar(Scalar::I32) => std::mem::align_of::<i32>(),
            Self::Scalar(Scalar::U32) => std::mem::align_of::<u32>(),
            Self::Scalar(Scalar::U64) => std::mem::align_of::<u64>(),
            Self::Glam(GlamType::Vec2) => std::mem::align_of::<glam::Vec2>(),
            Self::Glam(GlamType::Vec3) => std::mem::align_of::<glam::Vec3>(),
            Self::Glam(GlamType::Vec4) => std::mem::align_of::<glam::Vec4>(),
            // UVec4/IVec4 are repr(C) align-4 (no SIMD), unlike Vec4's align-16;
            // that's fine — 4 divides every 16-multiple offset, and exact placement
            // is proven by the emitted offset_of! asserts, which is also why the
            // generated-file preamble's align_of assert stays Vec4-only.
            Self::Glam(GlamType::IVec4) => std::mem::align_of::<glam::IVec4>(),
            Self::Glam(GlamType::UVec4) => std::mem::align_of::<glam::UVec4>(),
            Self::Glam(GlamType::Mat4) => std::mem::align_of::<glam::Mat4>(),
            Self::Struct(_) => return None,
            Self::Enum { tag, .. } => tag.size(),
            Self::Array { element, .. } => return element.rust_alignment(),
            // Addr<T> / ReadAddr<T> / ImmutableAddr<T> and BindlessHandle<T> are
            // repr(transparent) over u64 for every T
            Self::Address { .. } | Self::BindlessHandle(_) => std::mem::align_of::<u64>(),
            Self::BytePadding(length) => {
                panic!("[u8; {length}] padding is inserted after layout; it is not a source field")
            }
        };

        Some(alignment)
    }

    /// The generated type referenced by this field type (looking through arrays
    /// and address wrappers), if any. Does not traverse into that type's own
    /// fields, because the module defining that type imports its own field types.
    pub(super) fn dependency(&self) -> Option<&TypeId> {
        match self {
            Self::Struct(id) | Self::Enum { name: id, .. } => Some(id),
            Self::Array { element, .. } => element.dependency(),
            Self::Address { pointee, .. } => Some(pointee),
            Self::Scalar(_) | Self::Glam(_) | Self::BindlessHandle(_) | Self::BytePadding(_) => {
                None
            }
        }
    }
}

impl fmt::Display for GeneratedType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scalar(scalar) => formatter.write_str(match scalar {
                Scalar::F32 => "f32",
                Scalar::I32 => "i32",
                Scalar::U32 => "u32",
                Scalar::U64 => "u64",
            }),
            Self::Glam(glam_type) => formatter.write_str(match glam_type {
                GlamType::Vec2 => "glam::Vec2",
                GlamType::Vec3 => "glam::Vec3",
                GlamType::Vec4 => "glam::Vec4",
                GlamType::IVec4 => "glam::IVec4",
                GlamType::UVec4 => "glam::UVec4",
                GlamType::Mat4 => "glam::Mat4",
            }),
            Self::Struct(id) | Self::Enum { name: id, .. } => write!(formatter, "{id}"),
            Self::Array { element, length } => write!(formatter, "[{element}; {length}]"),
            Self::Address { access, pointee } => {
                let wrapper = match access {
                    PointerAccess::ReadWrite => "Addr",
                    PointerAccess::Read => "ReadAddr",
                    PointerAccess::Immutable => "ImmutableAddr",
                };

                write!(formatter, "{wrapper}<{pointee}>")
            }
            Self::BindlessHandle(shape) => {
                let marker = match shape {
                    DescriptorHandleShape::Sampler2D => "Sampler2D",
                    DescriptorHandleShape::RwTexture2D => "RwTexture2D",
                };

                write!(formatter, "BindlessHandle<{marker}>")
            }
            Self::BytePadding(length) => write!(formatter, "[u8; {length}]"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rendering_matches_the_emitted_rust_spellings() {
        let cases = [
            (GeneratedType::Scalar(Scalar::F32), "f32"),
            (GeneratedType::Scalar(Scalar::U64), "u64"),
            (GeneratedType::Glam(GlamType::Vec3), "glam::Vec3"),
            (GeneratedType::Glam(GlamType::Mat4), "glam::Mat4"),
            (GeneratedType::struct_type("Camera"), "Camera"),
            (
                GeneratedType::enum_type("Mode", EnumTagType::Uint32),
                "Mode",
            ),
            (
                GeneratedType::array(GeneratedType::Glam(GlamType::IVec4), 4),
                "[glam::IVec4; 4]",
            ),
            (
                GeneratedType::array(
                    GeneratedType::array(GeneratedType::struct_type("Inner"), 2),
                    3,
                ),
                "[[Inner; 2]; 3]",
            ),
            (
                GeneratedType::Address {
                    access: PointerAccess::ReadWrite,
                    pointee: TypeId::new("Particle"),
                },
                "Addr<Particle>",
            ),
            (
                GeneratedType::Address {
                    access: PointerAccess::Read,
                    pointee: TypeId::new("Cube"),
                },
                "ReadAddr<Cube>",
            ),
            (
                GeneratedType::Address {
                    access: PointerAccess::Immutable,
                    pointee: TypeId::new("Vertex"),
                },
                "ImmutableAddr<Vertex>",
            ),
            (
                GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D),
                "BindlessHandle<Sampler2D>",
            ),
            (
                GeneratedType::BindlessHandle(DescriptorHandleShape::RwTexture2D),
                "BindlessHandle<RwTexture2D>",
            ),
            (GeneratedType::BytePadding(12), "[u8; 12]"),
        ];

        for (generated_type, expected) in cases {
            assert_eq!(generated_type.to_string(), expected, "{generated_type:?}");
        }
    }

    /// The GPU alignment is the shader layout rule; the Rust alignment is what
    /// the emitted glam type actually has. They differ for several glam types,
    /// so neither query may stand in for the other.
    #[test]
    fn gpu_and_rust_alignments_are_independent() {
        let cases = [
            (GeneratedType::Scalar(Scalar::F32), 4, Some(4)),
            (GeneratedType::Scalar(Scalar::U64), 8, Some(8)),
            (GeneratedType::Glam(GlamType::Vec2), 8, Some(4)),
            (GeneratedType::Glam(GlamType::Vec3), 16, Some(4)),
            (GeneratedType::Glam(GlamType::Vec4), 16, Some(16)),
            (GeneratedType::Glam(GlamType::IVec4), 16, Some(4)),
            (GeneratedType::Glam(GlamType::UVec4), 16, Some(4)),
            (GeneratedType::Glam(GlamType::Mat4), 16, Some(16)),
            (GeneratedType::struct_type("Inner"), 16, None),
            (
                GeneratedType::enum_type("Mode", EnumTagType::Uint32),
                4,
                Some(4),
            ),
            (
                GeneratedType::enum_type("SignedMode", EnumTagType::Int32),
                4,
                Some(4),
            ),
            (
                GeneratedType::Address {
                    access: PointerAccess::Read,
                    pointee: TypeId::new("Inner"),
                },
                8,
                Some(8),
            ),
            (
                GeneratedType::BindlessHandle(DescriptorHandleShape::RwTexture2D),
                8,
                Some(8),
            ),
        ];

        for (generated_type, gpu, rust) in cases {
            assert_eq!(generated_type.gpu_alignment(), gpu, "{generated_type}");
            assert_eq!(generated_type.rust_alignment(), rust, "{generated_type}");
        }
    }

    #[test]
    fn nested_arrays_use_the_innermost_element_alignment() {
        let nested = GeneratedType::array(
            GeneratedType::array(GeneratedType::Glam(GlamType::UVec4), 2),
            3,
        );

        assert_eq!(
            nested.innermost_element(),
            &GeneratedType::Glam(GlamType::UVec4)
        );
        assert_eq!(nested.gpu_alignment(), 16);
        assert_eq!(nested.rust_alignment(), Some(4));
    }

    #[test]
    #[should_panic(expected = "[u8; 4] padding is inserted after layout")]
    fn padding_has_no_gpu_alignment() {
        GeneratedType::BytePadding(4).gpu_alignment();
    }

    #[test]
    #[should_panic(expected = "[u8; 4] padding is inserted after layout")]
    fn padding_has_no_rust_alignment() {
        GeneratedType::BytePadding(4).rust_alignment();
    }

    #[test]
    fn graph_resources_are_addresses_and_bindless_handles() {
        let cases = [
            (
                GeneratedType::Address {
                    access: PointerAccess::Immutable,
                    pointee: TypeId::new("Vertex"),
                },
                true,
            ),
            (
                GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D),
                true,
            ),
            (GeneratedType::struct_type("Vertex"), false),
            (GeneratedType::enum_type("Mode", EnumTagType::Uint32), false),
            (GeneratedType::Scalar(Scalar::U64), false),
            (
                GeneratedType::array(
                    GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D),
                    2,
                ),
                false,
            ),
        ];

        for (generated_type, expected) in cases {
            assert_eq!(
                generated_type.is_graph_resource(),
                expected,
                "{generated_type}"
            );
        }
    }

    #[test]
    fn dependencies_are_the_directly_named_definition() {
        let skinning = TypeId::new("VertexSkinning");
        let mode = TypeId::new("Mode");
        let cases = [
            (GeneratedType::Struct(skinning.clone()), Some(&skinning)),
            (
                GeneratedType::Enum {
                    name: mode.clone(),
                    tag: EnumTagType::Uint32,
                },
                Some(&mode),
            ),
            (
                GeneratedType::array(
                    GeneratedType::array(GeneratedType::Struct(skinning.clone()), 2),
                    3,
                ),
                Some(&skinning),
            ),
            (
                GeneratedType::Address {
                    access: PointerAccess::Immutable,
                    pointee: skinning.clone(),
                },
                Some(&skinning),
            ),
            (GeneratedType::Scalar(Scalar::U32), None),
            (
                GeneratedType::array(GeneratedType::Glam(GlamType::Vec4), 4),
                None,
            ),
            (
                GeneratedType::BindlessHandle(DescriptorHandleShape::Sampler2D),
                None,
            ),
            (GeneratedType::BytePadding(4), None),
        ];

        for (generated_type, expected) in cases {
            assert_eq!(generated_type.dependency(), expected, "{generated_type:?}");
        }
    }
}
