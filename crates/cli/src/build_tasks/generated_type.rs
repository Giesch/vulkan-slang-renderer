//! Field types for generated Rust shader structs, kept structured so codegen
//! passes can inspect them without parsing emitted Rust type strings.

use std::fmt;

use mltrs_slang_reflection::json::{DescriptorHandleShape, PointerAccess, ScalarType};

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
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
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
    /// a generated struct or enum
    Named(TypeId),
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
    pub(super) fn named(name: impl Into<String>) -> Self {
        Self::Named(TypeId::new(name))
    }

    pub(super) fn array(element: GeneratedType, length: usize) -> Self {
        Self::Array {
            element: Box::new(element),
            length,
        }
    }

    /// The generated type referenced by this field type (looking through arrays
    /// and address wrappers), if any. Does not traverse into that type's own
    /// fields, because the module defining that type imports its own field types.
    pub(super) fn dependency(&self) -> Option<&TypeId> {
        match self {
            Self::Named(id) => Some(id),
            Self::Array { element, .. } => element.dependency(),
            Self::Address { pointee, .. } => Some(pointee),
            Self::Scalar(_) | Self::Glam(_) | Self::BindlessHandle(_) | Self::BytePadding(_) => {
                None
            }
        }
    }
}

impl fmt::Display for GeneratedType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Scalar(scalar) => f.write_str(match scalar {
                Scalar::F32 => "f32",
                Scalar::I32 => "i32",
                Scalar::U32 => "u32",
                Scalar::U64 => "u64",
            }),
            Self::Glam(glam_type) => f.write_str(match glam_type {
                GlamType::Vec2 => "glam::Vec2",
                GlamType::Vec3 => "glam::Vec3",
                GlamType::Vec4 => "glam::Vec4",
                GlamType::IVec4 => "glam::IVec4",
                GlamType::UVec4 => "glam::UVec4",
                GlamType::Mat4 => "glam::Mat4",
            }),
            Self::Named(id) => write!(f, "{id}"),
            Self::Array { element, length } => write!(f, "[{element}; {length}]"),
            Self::Address { access, pointee } => {
                let wrapper = match access {
                    PointerAccess::ReadWrite => "Addr",
                    PointerAccess::Read => "ReadAddr",
                    PointerAccess::Immutable => "ImmutableAddr",
                };

                write!(f, "{wrapper}<{pointee}>")
            }
            Self::BindlessHandle(shape) => {
                let marker = match shape {
                    DescriptorHandleShape::Sampler2D => "Sampler2D",
                    DescriptorHandleShape::RwTexture2D => "RwTexture2D",
                };

                write!(f, "BindlessHandle<{marker}>")
            }
            Self::BytePadding(length) => write!(f, "[u8; {length}]"),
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
            (GeneratedType::named("Camera"), "Camera"),
            (
                GeneratedType::array(GeneratedType::Glam(GlamType::IVec4), 4),
                "[glam::IVec4; 4]",
            ),
            (
                GeneratedType::array(GeneratedType::array(GeneratedType::named("Inner"), 2), 3),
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

    #[test]
    fn dependencies_are_the_directly_named_definition() {
        let skinning = TypeId::new("VertexSkinning");
        let cases = [
            (GeneratedType::Named(skinning.clone()), Some(&skinning)),
            (
                GeneratedType::array(
                    GeneratedType::array(GeneratedType::Named(skinning.clone()), 2),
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
