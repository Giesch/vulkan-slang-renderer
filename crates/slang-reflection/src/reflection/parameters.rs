//! reflection generating a json format based on slangc's, implemented originally here:
//! https://github.com/shader-slang/slang/blob/master/source/slang/slang-reflection-json.cpp

use eros::{IntoUnion, ReshapeUnion, context};
use shader_slang as slang;

use crate::ShaderStage;
use crate::error::*;
use crate::json::*;

/// Failures reflecting the global parameters: the global's own shape, plus
/// its element struct's fields.
type GlobalParameterErrors = (
    UnsupportedGlobalParameter,
    InvalidParameterBlock,
    InvalidPushConstantBlock,
    FieldOutsideUniformLayout,
    UnexpectedVectorBinding,
    StructuredBufferField,
    UnsupportedArrayElement,
    UnsupportedPointer,
    UnsupportedDescriptorHandle,
    UnsupportedEnum,
);

pub struct Parameters {
    pub global_parameters: Vec<GlobalParameter>,
    pub entry_points: VertFragEntryPoints,
}

pub struct VertFragEntryPoints {
    pub vertex_entry_point: EntryPoint,
    pub fragment_entry_point: EntryPoint,
}

pub struct ComputeParameters {
    pub global_parameters: Vec<GlobalParameter>,
    pub compute_entry_point: EntryPoint,
    pub workgroup_size: [u32; 3],
}

pub fn reflect_entry_points(
    source_file_name: &str,
    program_layout: &slang::reflection::Shader,
) -> eros::Result<Parameters, ReflectionErrors> {
    let mut vertex_entry_point: Option<EntryPoint> = None;
    let mut fragment_entry_point: Option<EntryPoint> = None;

    let global_parameters = reflect_global_parameters(program_layout).widen()?;

    for entry_point in program_layout.entry_points() {
        let entry_point_name = entry_point.name().unwrap().to_string();
        let is_vertex_stage = entry_point.stage() == slang::Stage::Vertex;

        let mut params = vec![];
        for param in entry_point.parameters() {
            let parameter_name = param.name().unwrap().to_string();

            reject_non_varying_entry_point_parameter(param, &parameter_name, &entry_point_name)
                .union()?;

            let type_layout = param.type_layout().unwrap();

            let entry_point_param_json = match type_layout.kind() {
                slang::TypeKind::Struct if is_vertex_stage => {
                    eros::bail!(VertexStructInput {
                        entry_point_name,
                        parameter_name,
                        type_name: type_layout.name().unwrap_or("<unnamed>").to_string(),
                    });
                }

                slang::TypeKind::Struct => {
                    let fields =
                        reflect_struct_fields(type_layout, program_layout, &mut Vec::new())
                            .widen()?;
                    let type_name = type_layout.name().unwrap().to_string();

                    EntryPointParameter::Struct(StructEntryPointParameter {
                        parameter_name,
                        binding: param_binding(param),
                        type_name,
                        fields,
                    })
                }

                slang::TypeKind::Scalar => {
                    let semantic = param.semantic_name().map(str::to_string);
                    let scalar_type = scalar_from_slang(type_layout.scalar_type().unwrap());

                    let scalar_param = match semantic {
                        Some(semantic_name) => {
                            ScalarEntryPointParameter::Semantic(SemanticScalarEntryPointParameter {
                                parameter_name,
                                scalar_type,
                                semantic_name,
                            })
                        }

                        None => {
                            let binding = param_binding(param).unwrap();
                            ScalarEntryPointParameter::Bound(BoundScalarEntryPointParameter {
                                parameter_name,
                                scalar_type,
                                binding,
                            })
                        }
                    };

                    EntryPointParameter::Scalar(scalar_param)
                }

                kind => todo!("type kind reflection not implemented: {kind:?}"),
            };

            params.push(entry_point_param_json);
        }

        match entry_point.stage() {
            slang::Stage::Vertex => {
                vertex_entry_point = Some(EntryPoint {
                    entry_point_name,
                    stage: EntryPointStage::Vertex,
                    parameters: params,
                });
            }

            slang::Stage::Fragment => {
                fragment_entry_point = Some(EntryPoint {
                    entry_point_name,
                    stage: EntryPointStage::Fragment,
                    parameters: params,
                });
            }

            _ => todo!(),
        }
    }

    let missing = |stage| MissingEntryPoint {
        stage,
        source_file_name: source_file_name.to_string(),
    };
    let Some(vertex_entry_point) = vertex_entry_point else {
        eros::bail!(missing(ShaderStage::Vertex));
    };
    let Some(fragment_entry_point) = fragment_entry_point else {
        eros::bail!(missing(ShaderStage::Fragment));
    };

    require_one_parameter_block(&global_parameters).union()?;

    let entry_points = VertFragEntryPoints {
        vertex_entry_point,
        fragment_entry_point,
    };

    let parameters = Parameters {
        global_parameters,
        entry_points,
    };

    Ok(parameters)
}

fn require_one_parameter_block(
    global_parameters: &[GlobalParameter],
) -> Result<(), InvalidParameterBlock> {
    let count = global_parameters
        .iter()
        .filter(|parameter| matches!(parameter, GlobalParameter::ParameterBlock(_)))
        .count();

    if count != 1 {
        return Err(InvalidParameterBlock::Count { count });
    }

    Ok(())
}

/// Reflects the shader's global parameters: `ParameterBlock<T>` globals with at
/// least one field, plus at most one `[[vk::push_constant]] ConstantBuffer<T>`
/// block. [`require_one_parameter_block`] checks the block count afterwards.
fn reflect_global_parameters(
    program_layout: &slang::reflection::Shader,
) -> eros::Result<Vec<GlobalParameter>, GlobalParameterErrors> {
    let mut global_parameters: Vec<GlobalParameter> = vec![];
    let mut push_constant_block: Option<String> = None;

    for global_param in program_layout.parameters() {
        let parameter_name = global_param.name().unwrap().to_string();
        let type_layout = global_param.type_layout().unwrap();

        // we need to check for both un-annotated constant buffers that would become
        // descriptor-based uniform buffers,
        // and for globals with multiple parameter categories, which can mean
        // push constants containing an incorrect descriptor resource
        let annotated_as_push_constant = global_param
            .categories()
            .any(|category| category == slang::ParameterCategory::PushConstantBuffer);
        let is_constant_buffer = type_layout.kind() == slang::TypeKind::ConstantBuffer;
        let is_push_constant = is_constant_buffer && annotated_as_push_constant;

        if type_layout.kind() != slang::TypeKind::ParameterBlock && !is_push_constant {
            eros::bail!(UnsupportedGlobalParameter { parameter_name });
        }

        if is_push_constant {
            // add_push_constatant_range_for_constant_buffer hard-codes offset 0,
            // relying on slang emitting a single range; a second block would
            // silently overlap the first rather than sit after it.
            if let Some(first) = push_constant_block {
                eros::bail!(InvalidPushConstantBlock::Duplicate {
                    parameter_name,
                    first,
                });
            }
            push_constant_block = Some(parameter_name.clone());
        }

        let element_type_layout = type_layout.element_type_layout().unwrap();

        let element_type = match element_type_layout.kind() {
            slang::TypeKind::Struct => {
                let element_type_name = element_type_layout.name().unwrap().to_string();
                let fields =
                    reflect_struct_fields(element_type_layout, program_layout, &mut Vec::new())
                        .widen()?;

                ParameterBlockElementType {
                    type_name: element_type_name,
                    fields,
                }
            }

            k => unimplemented!("type kind reflection not implemented: {k:?}"),
        };

        let global_parameter = if is_push_constant {
            reject_descriptor_fields(&element_type.fields, &parameter_name).union()?;

            GlobalParameter::PushConstant(PushConstantGlobalParameter {
                parameter_name,
                element_size: element_type_layout.size(slang::ParameterCategory::Uniform),
                element_type,
            })
        } else {
            if element_type.fields.is_empty() {
                eros::bail!(InvalidParameterBlock::Empty {
                    parameter_name,
                    type_name: element_type.type_name,
                });
            }

            GlobalParameter::ParameterBlock(ParameterBlockGlobalParameter {
                parameter_name,
                element_type,
            })
        };

        global_parameters.push(global_parameter);
    }

    Ok(global_parameters)
}

/// An entry point parameter may only be a varying or a system value. Anything
/// else is a binding that codegen can't see; it reads only global parameters
/// for `Resources`. Slang has two routes here, both silent:
///
/// - a `uniform` parameter becomes an implicit push constant range
///   (docs/user-guide/a2-01-spirv-target-specific.md). We require exactly one
///   push block struct declared as an annotated global parameter.
/// - a parameter holding a resource becomes a *descriptor*, allocated a set of
///   its own by `add_entry_point_parameters` — which also displaces the
///   `ParameterBlock`'s set index, so it corrupts the sets that codegen does
///   know about rather than merely adding one that it doesn't.
fn reject_non_varying_entry_point_parameter(
    param: &slang::reflection::VariableLayout,
    parameter_name: &str,
    entry_point_name: &str,
) -> Result<(), UnsupportedEntryPointParameter> {
    // a uniform struct with a descriptor reports that descriptor's category
    // first, so the primary category alone is not enough to classify a parameter
    for category in param.categories() {
        match category {
            slang::ParameterCategory::VaryingInput | slang::ParameterCategory::VaryingOutput => {}

            slang::ParameterCategory::Uniform | slang::ParameterCategory::PushConstantBuffer => {
                return Err(UnsupportedEntryPointParameter::Uniform {
                    parameter_name: parameter_name.to_string(),
                    entry_point_name: entry_point_name.to_string(),
                });
            }

            other => {
                return Err(UnsupportedEntryPointParameter::Descriptor {
                    parameter_name: parameter_name.to_string(),
                    entry_point_name: entry_point_name.to_string(),
                    category: format!("{other:?}"),
                });
            }
        }
    }

    Ok(())
}

/// A descriptor-backed resource inside a push block is not allowed,
/// and would fail silently without an explicit check like this
fn reject_descriptor_fields(
    fields: &[StructField],
    block_name: &str,
) -> Result<(), InvalidPushConstantBlock> {
    for field in fields {
        match field {
            StructField::Resource(resource) => {
                return Err(InvalidPushConstantBlock::DescriptorField {
                    block_name: block_name.to_string(),
                    field_name: resource.field_name.clone(),
                });
            }

            StructField::Struct(nested) => {
                reject_descriptor_fields(&nested.struct_type.fields, block_name)?
            }

            _ => {}
        }
    }

    Ok(())
}

#[context(
    "Reflect fields of struct {}",
    struct_type_layout.name().unwrap_or("<unnamed>")
)]
fn reflect_struct_fields(
    struct_type_layout: &slang::reflection::TypeLayout,
    program_layout: &slang::reflection::Shader,
    pointee_stack: &mut Vec<String>,
) -> eros::Result<Vec<StructField>, StructFieldErrors> {
    let mut fields = vec![];

    for field in struct_type_layout.fields() {
        let field_name = field.name().unwrap().to_string();
        let field_semantic_name = field.semantic_name().map(str::to_string);
        let field_type_layout = field.type_layout().unwrap();

        let binding = param_binding(field);

        // Slang lays an enum out as its tag type (slang-type-layout.cpp), so
        // field_type_layout.kind() reports Scalar here and the match below would
        // silently degrade the field to its tag. The enum identity survives only
        // on the *declared* type, reached through the variable.
        if let Some(declared) = field.ty()
            && declared.kind() == slang::TypeKind::Enum
        {
            let Some(binding) = binding.filter(Binding::occupies_bytes) else {
                eros::bail!(FieldOutsideUniformLayout {
                    field_name,
                    kind: UniformOnlyFieldKind::Enum,
                });
            };

            let enum_struct_field = reflect_enum_field(field_name, binding, declared).union()?;
            fields.push(StructField::Enum(enum_struct_field));
            continue;
        }

        // DescriptorHandle lowers to a uint2;
        // avoid accidentally treating it as a vector below
        if let Some(declared) = field.ty() {
            let declared_name = declared_full_name(declared);
            if declared_name.starts_with("DescriptorHandle<") {
                let descriptor_handle_struct_field =
                    reflect_handle_field(field_name, binding, &declared_name).widen()?;

                fields.push(StructField::DescriptorHandle(
                    descriptor_handle_struct_field,
                ));

                continue;
            }
        }

        let field_json = match field_type_layout.kind() {
            slang::TypeKind::Scalar => {
                let slang_scalar_type = field_type_layout.scalar_type().unwrap();
                let scalar_type = scalar_from_slang(slang_scalar_type);

                StructField::Scalar(ScalarStructField {
                    field_name,
                    binding: binding.unwrap(),
                    scalar_type,
                })
            }

            slang::TypeKind::Vector => {
                let vec_elem_count = field_type_layout.element_count().unwrap();

                let vec_element_type_layout = field_type_layout.element_type_layout().unwrap();

                let slang_scalar_type = vec_element_type_layout.scalar_type().unwrap();

                let scalar_type = scalar_from_slang(slang_scalar_type);
                let vec_elem_type =
                    VectorElementType::Scalar(ScalarVectorElementType { scalar_type });

                let vec_struct_field = match (binding, field_semantic_name) {
                    (None, Some(field_semantic)) => {
                        VectorStructField::Semantic(SemanticVectorStructField {
                            field_name,
                            semantic_name: field_semantic,
                            element_count: vec_elem_count,
                            element_type: vec_elem_type,
                        })
                    }

                    (Some(field_binding), _optional_semantic) => {
                        VectorStructField::Bound(BoundVectorStructField {
                            field_name,
                            binding: field_binding,
                            element_count: vec_elem_count,
                            element_type: vec_elem_type,
                        })
                    }

                    (binding, semantic) => {
                        eros::bail!(UnexpectedVectorBinding {
                            field_name,
                            binding,
                            semantic,
                        });
                    }
                };

                StructField::Vector(vec_struct_field)
            }

            slang::TypeKind::Matrix => {
                let row_count = field_type_layout.row_count().unwrap();
                let column_count = field_type_layout.column_count().unwrap();

                let mat_element_type_layout = field_type_layout.element_type_layout().unwrap();

                let scalar_type = scalar_from_slang(mat_element_type_layout.scalar_type().unwrap());
                let element_type =
                    VectorElementType::Scalar(ScalarVectorElementType { scalar_type });

                StructField::Matrix(MatrixStructField {
                    field_name,
                    binding: binding.expect("matrix field without binding"),
                    row_count,
                    column_count,
                    element_type,
                })
            }

            slang::TypeKind::Struct => {
                let field_fields =
                    reflect_struct_fields(field_type_layout, program_layout, pointee_stack)?;
                let field_type_name = field_type_layout.name().unwrap().to_string();

                StructField::Struct(StructStructField {
                    field_name,
                    binding: binding.expect("struct field without binding"),
                    struct_type: StructFieldType {
                        type_name: field_type_name,
                        fields: field_fields,
                    },
                })
            }

            slang::TypeKind::Resource => {
                let shape = field_type_layout.resource_shape().unwrap();

                let resource_shape = match shape.base() {
                    slang::BaseShape::Texture2D => {
                        let access = field_type_layout.resource_access();
                        if access == Some(slang::ResourceAccess::ReadWrite) {
                            ResourceShape::RWTexture2D
                        } else {
                            ResourceShape::Texture2D
                        }
                    }
                    slang::BaseShape::StructuredBuffer => {
                        eros::bail!(StructuredBufferField { field_name });
                    }
                    s => todo!("unhandled slang base shape: {s:?}"),
                };

                let result_type = field_type_layout.resource_result_type().unwrap();
                let result_type = match result_type.kind() {
                    slang::TypeKind::Vector => {
                        let element_count = result_type.element_count();

                        let scalar_type = scalar_from_slang(result_type.scalar_type());
                        let element_type =
                            VectorElementType::Scalar(ScalarVectorElementType { scalar_type });

                        ResourceResultType::Vector(VectorResultType {
                            element_count,
                            element_type,
                        })
                    }

                    slang::TypeKind::Struct => {
                        let element_type_layout = field_type_layout.element_type_layout().unwrap();
                        let element_type_name = element_type_layout.name().unwrap().to_string();

                        let struct_fields = reflect_struct_fields(
                            element_type_layout,
                            program_layout,
                            &mut Vec::new(),
                        )?;

                        let struct_result_type = StructResultType {
                            type_name: element_type_name,
                            fields: struct_fields,
                        };

                        ResourceResultType::Struct(struct_result_type)
                    }

                    slang::TypeKind::Scalar => {
                        let scalar_type = scalar_from_slang(result_type.scalar_type());
                        ResourceResultType::Scalar(ScalarResultType { scalar_type })
                    }

                    k => todo!("result type kind not handled: {k:?}"),
                };

                StructField::Resource(ResourceStructField {
                    field_name,
                    binding: binding.expect("resource struct field without binding"),
                    resource_shape,
                    result_type,
                })
            }

            slang::TypeKind::Pointer => {
                let ptr_type = field_type_layout.ty().unwrap();
                let ptr_type_name = declared_full_name(ptr_type);

                // A default `T*` pointee uses slang's natural (C-like) layout, which
                // reflection misreports for layout-annotated pointers and glam types
                // cannot always express; only std430 pointees are supported.
                let layout_arg = ptr_type_name
                    .trim_end_matches('>')
                    .rsplit(',')
                    .next()
                    .map(str::trim)
                    .unwrap_or_default();
                eros::ensure!(
                    layout_arg == "Std430DataLayout",
                    UnsupportedPointer::NonStd430Layout {
                        field_name,
                        pointer_type: ptr_type_name,
                    }
                );

                // The Access generic argument prints as its enum case name
                // (e.g. `Ptr<T, Access.Read, AddressSpace.Device, Std430DataLayout>`).
                let generic_args: Vec<&str> = ptr_type_name
                    .trim_end_matches('>')
                    .split(',')
                    .map(str::trim)
                    .collect();
                let access = if generic_args.contains(&"Access.Read") {
                    PointerAccess::Read
                } else if generic_args.contains(&"Access.Immutable") {
                    PointerAccess::Immutable
                } else {
                    PointerAccess::ReadWrite
                };

                // The pointer's own element_type_layout() reports default-layout
                // offsets even for Std430DataLayout pointers; query the std430
                // layout explicitly.
                let pointee_ty = field_type_layout
                    .element_type_layout()
                    .unwrap()
                    .ty()
                    .unwrap();
                let pointee_layout = program_layout
                    .type_layout(pointee_ty, slang::LayoutRules::DefaultStructuredBuffer)
                    .expect("failed to lay out pointer pointee type");

                eros::ensure!(
                    pointee_layout.kind() == slang::TypeKind::Struct,
                    UnsupportedPointer::NonStructPointee {
                        field_name,
                        pointee_kind: format!("{:?}", pointee_layout.kind()),
                    }
                );

                let pointee_type_name = pointee_layout.name().unwrap().to_string();

                // Pointee fields embed inline in the reflection JSON, so a
                // pointer cycle cannot be represented.
                if pointee_stack.contains(&pointee_type_name) {
                    eros::bail!(UnsupportedPointer::Cycle {
                        field_name,
                        pointee_type_name,
                        chain: pointee_stack.clone(),
                    });
                }
                pointee_stack.push(pointee_type_name.clone());
                let pointee_fields =
                    reflect_struct_fields(pointee_layout, program_layout, pointee_stack)?;
                pointee_stack.pop();

                let pointee_size = pointee_layout.size(slang::ParameterCategory::Uniform);

                StructField::Pointer(PointerStructField {
                    field_name,
                    binding: binding.expect("pointer field without binding"),
                    pointee_type: StructFieldType {
                        type_name: pointee_type_name,
                        fields: pointee_fields,
                    },
                    pointee_size,
                    access,
                })
            }

            slang::TypeKind::Array => {
                let Some(field_binding) = binding.filter(Binding::occupies_bytes) else {
                    eros::bail!(FieldOutsideUniformLayout {
                        field_name,
                        kind: UniformOnlyFieldKind::Array,
                    });
                };

                let element_count = field_type_layout
                    .element_count()
                    .expect("array field without element count");
                let element_type_layout = field_type_layout.element_type_layout().unwrap();
                let element_stride =
                    field_type_layout.element_stride(slang::ParameterCategory::Uniform);

                let element_kind = element_type_layout.kind();
                let component_count = element_type_layout.element_count().unwrap_or(0);
                let element_scalar_type = element_type_layout
                    .element_type_layout()
                    .and_then(|l| l.scalar_type())
                    .map(scalar_from_slang);

                validate_array_element(
                    &field_name,
                    element_kind,
                    component_count,
                    element_scalar_type,
                    element_stride,
                )
                .union()?;

                StructField::Array(ArrayStructField {
                    field_name,
                    binding: field_binding,
                    element_scalar_type: element_scalar_type
                        .expect("validated as a vector element"),
                    element_count,
                    element_stride,
                })
            }

            k => todo!("field type layout kind not handled: {k:?}"),
        };

        fields.push(field_json);
    }

    Ok(fields)
}

/// A slang type's declared full name, eg.
/// `Ptr<Item, Access.Immutable, AddressSpace.Device, Std430DataLayout>` or
/// `DescriptorHandle<Sampler2D<vector<float,4>>>`. This is the only place where
/// some type identities survive: a pointer's layout annotation and a descriptor
/// handle both vanish from the *layout* type.
fn declared_full_name(ty: &slang::reflection::Type) -> String {
    ty.full_name()
        .map(|blob| String::from_utf8_lossy(blob.as_slice()).to_string())
        .unwrap_or_default()
}

/// Reflects a `DescriptorHandle<T>` field off its declared full name.
/// This is the only place where the handle survives (see [`declared_full_name`]).
///
/// `declared_name` is known to start with `DescriptorHandle<`; this function
/// only decides whether the rest of it is a shape that the heap can serve.
fn reflect_handle_field(
    field_name: String,
    binding: Option<Binding>,
    declared_name: &str,
) -> eros::Result<
    DescriptorHandleStructField,
    (UnsupportedDescriptorHandle, FieldOutsideUniformLayout),
> {
    // Slang prints an array's declared name as the element's with `[N]`
    // appended, so the prefix alone matches `DescriptorHandle<...>[4]` too.
    // Splitting it off first matters: accepting would emit one 8-byte field for
    // a 32-byte slot, and the resulting failure is a compile error inside
    // *generated* code rather than a message naming the field.
    eros::ensure!(
        declared_name.ends_with('>'),
        UnsupportedDescriptorHandle::Array {
            field_name,
            declared_name: declared_name.to_string(),
        }
    );

    let Some(inner) = declared_name
        .strip_prefix("DescriptorHandle<")
        .and_then(|s| s.strip_suffix('>'))
    else {
        eros::bail!(UnsupportedDescriptorHandle::Unparseable {
            field_name,
            declared_name: declared_name.to_string(),
        });
    };

    let shape = if inner.starts_with("Sampler2D<") {
        DescriptorHandleShape::Sampler2D
    } else if inner.starts_with("RWTexture2D<") {
        DescriptorHandleShape::RwTexture2D
    } else {
        eros::bail!(UnsupportedDescriptorHandle::UnsupportedShape {
            field_name,
            declared_name: declared_name.to_string(),
        });
    };

    // A handle in a varying-input position reflects as VaryingInput, which
    // occupies no bytes, so it has no field in the generated struct. Rejecting
    // here rather than in the Vector arm is also what keeps the guard above
    // ungated on the binding.
    let Some(binding) = binding.filter(Binding::occupies_bytes) else {
        eros::bail!(FieldOutsideUniformLayout {
            field_name,
            kind: UniformOnlyFieldKind::DescriptorHandle,
        });
    };

    Ok(DescriptorHandleStructField {
        field_name,
        binding,
        shape,
    })
}

/// Only 16-byte vector elements (float4/int4/uint4) have stride == size in
/// BOTH std140 and std430; every other element type would need stride-aware
/// padding that the codegen doesn't model (std140 rounds float[N]/float2[N]/
/// float3[N] strides up to 16, and struct elements get struct-size rounding).
fn validate_array_element(
    field_name: &str,
    element_kind: slang::TypeKind,
    component_count: usize,
    scalar_type: Option<ScalarType>,
    reflected_stride: usize,
) -> Result<(), UnsupportedArrayElement> {
    let supported_element = element_kind == slang::TypeKind::Vector
        && component_count == 4
        && matches!(
            scalar_type,
            Some(ScalarType::Float32 | ScalarType::Int32 | ScalarType::Uint32)
        );

    if !supported_element || reflected_stride != 16 {
        return Err(UnsupportedArrayElement {
            field_name: field_name.to_string(),
            element_kind: format!("{element_kind:?}"),
            component_count,
            scalar_type,
            stride: reflected_stride,
        });
    }

    Ok(())
}

/// Reflects a slang enum field off its *declared* type. On an Enum-kind Type,
/// slang overloads the struct-field API to mean enum cases: `fields()` yields
/// the cases and `element_type()` yields the tag type
/// (see spReflectionType_GetFieldByIndex / _GetElementType).
fn reflect_enum_field(
    field_name: String,
    binding: Binding,
    enum_type: &slang::reflection::Type,
) -> Result<EnumStructField, UnsupportedEnum> {
    // slang synthesizes a name for an anonymous enum rather than reporting none,
    // and that name is neither meaningful to a caller nor a legal Rust type name
    // under clippy's non_camel_case_types
    let Some(type_name) = enum_type
        .name()
        .filter(|n| !n.starts_with("SLANG_anonymous"))
    else {
        return Err(UnsupportedEnum::Anonymous { field_name });
    };
    let type_name = type_name.to_string();

    let Some(tag_type_layout) = enum_type.element_type() else {
        return Err(UnsupportedEnum::MissingTagType {
            type_name,
            field_name,
        });
    };
    let tag_type = enum_tag_from_slang(tag_type_layout.scalar_type(), &type_name)?;

    let mut cases: Vec<EnumCase> = vec![];
    for case in enum_type.fields() {
        let Some(name) = case.name() else {
            return Err(UnsupportedEnum::UnnamedCase { type_name });
        };
        let Some(raw_value) = case.default_value_int() else {
            return Err(UnsupportedEnum::NonConstantCase {
                type_name,
                case_name: name.to_string(),
            });
        };
        let value = normalize_case_value(raw_value, tag_type, &type_name, name)?;

        if let Some(clash) = cases.iter().find(|c| c.value == value) {
            return Err(UnsupportedEnum::DuplicateDiscriminant {
                type_name,
                first_case: clash.name.clone(),
                second_case: name.to_string(),
                value,
            });
        }

        cases.push(EnumCase {
            name: name.to_string(),
            value,
        });
    }

    if cases.is_empty() {
        return Err(UnsupportedEnum::Empty { type_name });
    }

    Ok(EnumStructField {
        field_name,
        binding,
        enum_type: EnumFieldType {
            type_name,
            tag_type,
            cases,
        },
    })
}

/// NOTE deliberately not `scalar_from_slang`: widening that one would also start
/// accepting plain `int` scalar fields that codegen does not support.
fn enum_tag_from_slang(
    scalar: slang::ScalarType,
    type_name: &str,
) -> Result<EnumTagType, UnsupportedEnum> {
    match scalar {
        slang::ScalarType::Uint32 => Ok(EnumTagType::Uint32),
        slang::ScalarType::Int32 => Ok(EnumTagType::Int32),

        // A uint8_t/uint16_t tag lays out fine, but *reading* one makes slang
        // emit Int8/Int16 and UniformAndStorageBuffer{8,16}BitAccess. Those are
        // optional Vulkan feature bits, and requiring them would narrow the
        // supported hardware for a tag width that no shader here needs.
        slang::ScalarType::Uint8 | slang::ScalarType::Uint16 | slang::ScalarType::Int16 => {
            Err(UnsupportedEnum::NarrowTagType {
                type_name: type_name.to_string(),
                tag_type: format!("{scalar:?}"),
            })
        }

        other => Err(UnsupportedEnum::UnsupportedTagType {
            type_name: type_name.to_string(),
            tag_type: format!("{other:?}"),
        }),
    }
}

/// `default_value_int` returns i64, so an unsigned case may arrive sign-extended
/// (a `uint` case of 0xFFFFFFFF as -1). Emitting that verbatim into a
/// `match value: u32` would not compile, so normalize into the tag's range here.
fn normalize_case_value(
    raw: i64,
    tag_type: EnumTagType,
    type_name: &str,
    case_name: &str,
) -> Result<i64, UnsupportedEnum> {
    let normalized = match tag_type {
        EnumTagType::Int32 => i32::try_from(raw).map(i64::from).ok(),
        EnumTagType::Uint32 => u32::try_from(raw)
            .map(i64::from)
            .ok()
            .or_else(|| i32::try_from(raw).map(|v| i64::from(v as u32)).ok()),
    };

    normalized.ok_or_else(|| UnsupportedEnum::CaseOutOfRange {
        type_name: type_name.to_string(),
        case_name: case_name.to_string(),
        value: raw,
        tag_type,
    })
}

fn scalar_from_slang(scalar: slang::ScalarType) -> ScalarType {
    match scalar {
        slang::ScalarType::Int32 => ScalarType::Int32,
        slang::ScalarType::Uint32 => ScalarType::Uint32,
        slang::ScalarType::Uint64 => ScalarType::Uint64,
        slang::ScalarType::Float32 => ScalarType::Float32,
        k => todo!("slang scalar type not handled: {k:?}"),
    }
}

// returns None for a param with a semantic,
// where value will be provided by the driver
pub fn reflect_compute_entry_point(
    source_file_name: &str,
    program_layout: &slang::reflection::Shader,
) -> eros::Result<ComputeParameters, ReflectionErrors> {
    let global_parameters = reflect_global_parameters(program_layout).widen()?;

    let mut compute_entry_point: Option<(EntryPoint, [u32; 3])> = None;

    for entry_point in program_layout.entry_points() {
        let entry_point_name = entry_point.name().unwrap().to_string();

        // Compute entry point parameters are system values (SV_DispatchThreadID, etc.)
        // and don't need to be reflected for code generation — but they still have
        // to be walked, because a `uniform` parameter here is promoted to a push
        // constant range that bypasses the annotated-global route read by codegen.
        let params = vec![];
        for param in entry_point.parameters() {
            let parameter_name = param.name().unwrap().to_string();
            reject_non_varying_entry_point_parameter(param, &parameter_name, &entry_point_name)
                .union()?;
        }

        match entry_point.stage() {
            slang::Stage::Compute => {
                let tgs = entry_point.compute_thread_group_size();
                let workgroup_size = [tgs[0] as u32, tgs[1] as u32, tgs[2] as u32];

                let entry_point = EntryPoint {
                    entry_point_name,
                    stage: EntryPointStage::Compute,
                    parameters: params,
                };
                compute_entry_point = Some((entry_point, workgroup_size));
            }

            other => {
                eros::bail!(UnexpectedEntryPointStage {
                    expected: ShaderStage::Compute,
                    found: format!("{other:?}"),
                    source_file_name: source_file_name.to_string(),
                });
            }
        }
    }

    let Some((compute_entry_point, workgroup_size)) = compute_entry_point else {
        eros::bail!(MissingEntryPoint {
            stage: ShaderStage::Compute,
            source_file_name: source_file_name.to_string(),
        });
    };

    require_one_parameter_block(&global_parameters).union()?;

    Ok(ComputeParameters {
        global_parameters,
        compute_entry_point,
        workgroup_size,
    })
}

fn param_binding(param: &slang::reflection::VariableLayout) -> Option<Binding> {
    let category = param.category().unwrap();

    let offset = param.offset(category);
    let size = param.type_layout().unwrap().size(category);

    match category {
        slang::ParameterCategory::Uniform => {
            Some(Binding::Uniform(OffsetSizeBinding { offset, size }))
        }

        slang::ParameterCategory::PushConstantBuffer => {
            Some(Binding::PushConstant(OffsetSizeBinding { offset, size }))
        }

        slang::ParameterCategory::DescriptorTableSlot => {
            Some(Binding::DescriptorTableSlot(IndexCountBinding {
                index: offset,
                count: size,
            }))
        }
        slang::ParameterCategory::VaryingInput => Some(Binding::VaryingInput(IndexCountBinding {
            index: offset,
            count: size,
        })),
        slang::ParameterCategory::ConstantBuffer => {
            Some(Binding::ConstantBuffer(IndexCountBinding {
                index: offset,
                count: size,
            }))
        }

        slang::ParameterCategory::None => None,

        c => todo!("param category not handled: {c:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_one_parameter_block_rejects_zero_or_multiple_blocks() {
        let reflection: ReflectionJson =
            serde_json::from_str(include_str!("../fixtures/basic_triangle.json")).unwrap();
        require_one_parameter_block(&reflection.global_parameters).unwrap();

        assert!(matches!(
            require_one_parameter_block(&[]),
            Err(InvalidParameterBlock::Count { count: 0 })
        ));

        let blocks = [
            reflection.global_parameters[0].clone(),
            reflection.global_parameters[0].clone(),
        ];
        assert!(matches!(
            require_one_parameter_block(&blocks),
            Err(InvalidParameterBlock::Count { count: 2 })
        ));
    }

    #[test]
    fn vec4_array_elements_are_accepted() {
        for scalar in [ScalarType::Float32, ScalarType::Int32, ScalarType::Uint32] {
            validate_array_element("ok", slang::TypeKind::Vector, 4, Some(scalar), 16)
                .expect("float4/int4/uint4 elements with stride 16 must be accepted");
        }
    }

    #[test]
    fn non_vec4_array_elements_are_rejected() {
        let rejected = [
            // scalar elements: float[N] (std140 rounds the stride up to 16)
            ("bad", slang::TypeKind::Scalar, 0, None, 16),
            // small vector elements: float2[N] / float3[N]
            (
                "bad",
                slang::TypeKind::Vector,
                2,
                Some(ScalarType::Float32),
                16,
            ),
            (
                "bad",
                slang::TypeKind::Vector,
                3,
                Some(ScalarType::Float32),
                16,
            ),
            // unsupported element scalar type
            (
                "bad",
                slang::TypeKind::Vector,
                4,
                Some(ScalarType::Uint64),
                32,
            ),
            // struct elements (struct-size stride rounding)
            ("bad", slang::TypeKind::Struct, 0, None, 32),
            // a 16-byte vector whose reflected stride still disagrees
            (
                "bad",
                slang::TypeKind::Vector,
                4,
                Some(ScalarType::Float32),
                32,
            ),
        ];

        for (name, kind, components, scalar, stride) in rejected {
            let err = validate_array_element(name, kind, components, scalar, stride).expect_err(
                &format!(
                    "must reject element kind {kind:?}, {components} components, \
                    scalar {scalar:?}, stride {stride}"
                ),
            );

            let message = err.to_string();
            assert!(
                message.contains(
                    "array field 'bad': only float4/int4/uint4 element arrays are supported"
                ),
                "unexpected rejection message: {message}"
            );
            assert!(
                message.contains("use a BDA buffer of flat structs, or named fields"),
                "rejection message must point at the alternatives: {message}"
            );
        }
    }
}
