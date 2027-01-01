use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn run(command: &mut Command, label: &str) -> Output {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("{label}: {error}"));
    if !output.status.success() {
        panic!(
            "{label} failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    output
}

fn bytes_literal(path: &Path) -> String {
    fs::read(path)
        .unwrap()
        .into_iter()
        .map(|byte| byte.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn copy_fixture_from(group: &str, name: &str, destination: &Path) {
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(group)
            .join(name),
        destination.join(name),
    )
    .unwrap();
}

#[path = "support/roc_app.rs"]
mod roc_app;

use roc_app::write_app_main;

fn copy_fixture(name: &str, destination: &Path) {
    copy_fixture_from("shaders", name, destination);
}

fn roc_test(roc: &std::ffi::OsStr, generated: &Path, consumer: &Path) -> Output {
    Command::new(roc)
        .arg("test")
        .arg(format!("--main={}", generated.join("main.roc").display()))
        .arg(consumer)
        .current_dir(std::env::temp_dir())
        .output()
        .expect("failed to execute roc test")
}

#[test]
#[ignore = "explicit real-Roc gate; run with just roc-codegen-test"]
fn real_roc_codegen_gate() {
    let roc = std::ffi::OsStr::new("roc");
    let version = run(Command::new(roc).arg("version"), "roc version");
    println!("compiler executable: selected `roc` on PATH");
    println!(
        "compiler version: {}",
        String::from_utf8_lossy(&version.stdout).trim()
    );

    let project = std::env::temp_dir().join(format!("mltrs-roc-gate-{}", uuid::Uuid::new_v4()));
    let source = project.join("shaders/source");
    let compiled = project.join("compiled with space");
    let generated = project.join("Generated");
    fs::create_dir_all(&source).unwrap();
    fs::write(project.join("main.roc"), "package [] {}\n").unwrap();
    for name in [
        "basic_triangle.shader.slang",
        "particle_update.compute.slang",
        "particles.slang",
        "mltrs.slang",
    ] {
        copy_fixture(name, &source);
    }

    for name in [
        "roc_shared.shader.slang",
        "roc_blocks.shader.slang",
        "roc_tint.shader.slang",
        "ownership.shader.slang",
        "ownership_shared.slang",
        "ownership_leaf.slang",
    ] {
        copy_fixture_from("roc_codegen", name, &source);
    }
    copy_fixture_from("alignment", "vertex_pulling_float3.shader.slang", &source);
    run(
        Command::new(env!("CARGO_BIN_EXE_mltrs"))
            .args(["shaders", "compile", "--crate-dir"])
            .arg(&project)
            .args(["--compiled-dir"])
            .arg(&compiled)
            .current_dir(std::env::temp_dir()),
        "fresh Roc generation",
    );
    for name in [
        "SyntheticReflection.roc",
        "SyntheticConsumer.roc",
        "BlockConsumer.roc",
        "RenderGraphConsumer.roc",
        "RenderGraphNegative.roc",
    ] {
        copy_fixture_from("roc_codegen", name, &generated);
    }
    write_app_main(&generated);
    run(
        Command::new(roc).args(["fmt", "--check"]).arg(&generated),
        "roc fmt --check generated tree",
    );
    for module in [
        "BasicTriangle.roc",
        "Mltrs.roc",
        "Ownership.roc",
        "OwnershipLeaf.roc",
        "OwnershipShared.roc",
        "Particles.roc",
        "ParticleUpdate.roc",
        "RocBlocks.roc",
        "RocTint.roc",
        "RocShared.roc",
        "ShaderAtlas.roc",
        "VertexPullingFloat3.roc",
        "SyntheticReflection.roc",
        "RenderGraphNegative.roc",
    ] {
        run(
            Command::new(roc)
                .arg("check")
                .arg(format!("--main={}", generated.join("main.roc").display()))
                .arg(generated.join(module))
                .current_dir(std::env::temp_dir()),
            &format!("roc check {module}"),
        );
    }

    let vertex = bytes_literal(&compiled.join("basic_triangle.vert.spv"));
    let fragment = bytes_literal(&compiled.join("basic_triangle.frag.spv"));
    let compute = bytes_literal(&compiled.join("particle_update.comp.spv"));
    let particle_vertex = bytes_literal(&compiled.join("roc_shared.vert.spv"));
    let particle_fragment = bytes_literal(&compiled.join("roc_shared.frag.spv"));
    let consumer = generated.join("Consumer.roc");
    let consumer_source = format!(
        r#"import pf.ShaderReflection
import BasicTriangle
import Mltrs
import Ownership
import Particles
import ParticleUpdate
import ShaderAtlas

Consumer := {{}}

vertex : BasicTriangle.Vertex
vertex = {{ position: {{ x: 1.0, y: 2.0, z: 3.0 }}, color: {{ x: 0.25, y: 0.5, z: 0.75 }} }}

particle : Particles.Particle
particle = {{ position: {{ x: 4.0, y: 5.0 }}, velocity: {{ x: 6.0, y: 7.0 }}, color: {{ x: 0.1, y: 0.2, z: 0.3, w: 0.4 }} }}

address : ShaderReflection.PointerAddress
address = ShaderReflection.PointerAddress.(18446744073709551615)

row = {{ x: 1.0, y: 2.0, z: 3.0, w: 4.0 }}

matrices : Mltrs.MvpMatrices
matrices = {{ model: {{ row_0: row, row_1: row, row_2: row, row_3: row }}, view: {{ row_0: row, row_1: row, row_2: row, row_3: row }}, proj: {{ row_0: row, row_1: row, row_2: row, row_3: row }} }}

params : ParticleUpdate.SimParams
params = {{ particles_in: address, particles_out: ShaderReflection.PointerAddress.(0), delta_time: 0.016 }}

local_params : Ownership.LocalParams
local_params = {{ payload: {{ data: {{ color: row }}, mode: On }} }}

expect ShaderAtlas.basic_triangle.stages.vertex == [{vertex}]
expect ShaderAtlas.basic_triangle.stages.fragment == [{fragment}]
expect ShaderAtlas.particle_update.stages.compute == [{compute}]
expect ShaderAtlas.roc_shared.stages.vertex == [{particle_vertex}]
expect ShaderAtlas.roc_shared.stages.fragment == [{particle_fragment}]
expect ShaderAtlas.basic_triangle.reflection.source_file_name == "basic_triangle.shader.slang"
expect ShaderAtlas.basic_triangle.reflection.vertex_entry_point.entry_point_name == "vertexMain"
expect ShaderAtlas.basic_triangle.reflection.fragment_entry_point.entry_point_name == "fragmentMain"
expect ShaderAtlas.particle_update.reflection.compute_entry_point.entry_point_name == "computeMain"
expect ShaderAtlas.particle_update.reflection.workgroup_size == {{ x: 256, y: 1, z: 1 }}
expect ShaderAtlas.shaders_source_dir == "shaders/source"
expect ShaderAtlas.shader_names |> List.contains("vertex_pulling_float3")
expect vertex.position.z == 3.0
expect particle.velocity.y == 7.0
expect matrices.model.row_2.w == 4.0
expect params.particles_in == ShaderReflection.PointerAddress.(18446744073709551615)
expect List.len(Particles.Particle.to_bytes(particle)) == 32
expect List.len(local_params.to_bytes()) == Ownership.LocalParams.gpu_size.to_u64()
expect List.sublist(local_params.to_bytes(), {{ start: 16, len: 4 }}) == [7, 0, 0, 0]
"#
    );
    fs::write(&consumer, consumer_source).unwrap();
    run(
        Command::new(roc).arg("fmt").arg(&consumer),
        "format consumer",
    );
    run(
        &mut {
            let mut command = Command::new(roc);
            command
                .arg("fmt")
                .arg("--check")
                .arg(&consumer)
                .current_dir(std::env::temp_dir());
            command
        },
        "consumer format check",
    );
    let evaluated = roc_test(roc, &generated, &consumer);
    assert!(
        String::from_utf8_lossy(&evaluated.stdout).contains("All (19) tests passed"),
        "{}",
        String::from_utf8_lossy(&evaluated.stdout)
    );
    let synthetic = roc_test(roc, &generated, &generated.join("SyntheticConsumer.roc"));
    assert!(
        synthetic.status.success()
            && String::from_utf8_lossy(&synthetic.stdout).contains("All (22) tests passed"),
        "{}{}",
        String::from_utf8_lossy(&synthetic.stdout),
        String::from_utf8_lossy(&synthetic.stderr)
    );

    let blocks = roc_test(roc, &generated, &generated.join("BlockConsumer.roc"));
    assert!(
        blocks.status.success()
            && String::from_utf8_lossy(&blocks.stdout).contains("All (42) tests passed"),
        "{}{}",
        String::from_utf8_lossy(&blocks.stdout),
        String::from_utf8_lossy(&blocks.stderr)
    );

    // Render graphs built from generated modules through the platform API.
    let graphs = roc_test(roc, &generated, &generated.join("RenderGraphConsumer.roc"));
    assert!(
        graphs.status.success()
            && String::from_utf8_lossy(&graphs.stdout).contains("All (20) tests passed"),
        "{}{}",
        String::from_utf8_lossy(&graphs.stdout),
        String::from_utf8_lossy(&graphs.stderr)
    );

    // Render graph misuse is a type error; `RenderGraphNegative.roc` checking
    // cleanly above is the positive control each case edits.
    let control = fs::read_to_string(generated.join("RenderGraphNegative.roc")).unwrap();
    let control_line =
        "checked = RenderGraph.draw_indexed(pipe, indices, params, triangle_bindings)";
    assert!(control.contains(control_line));
    for (name, misuse) in [
        (
            "WrongBufferElement",
            "RenderGraph.draw_indexed(pipe, indices, params, { vertices: particles.addr() })",
        ),
        (
            "IndirectShaderAsGraphics",
            "ResourcePlanner.graphics_pipeline(planner4, { name: \"pull\", shader: VertexPullingFloat3.shader, uniform: pull_params, raster })",
        ),
        (
            "MissingPushConstant",
            "RenderGraph.draw_vertex_count(blocks_pipe, block_params, 3, block_bindings)",
        ),
        (
            "PushOnNoPushPipeline",
            "RenderGraph.draw_indexed_with_push(pipe, indices, params, triangle_bindings, { data: {}, bindings: {} })",
        ),
        (
            "WrongPipelineUniformType",
            "ResourcePlanner.graphics_pipeline(planner4, { name: \"triangle\", shader: BasicTriangle.shader, uniform: pull_params, raster })",
        ),
        (
            "WrongCommandUniformType",
            "RenderGraph.draw_indexed(pipe, indices, pull_params, pull_bindings)",
        ),
        (
            "IndirectArgsNotCommands",
            "RenderGraph.draw_indexed_indirect(pull_pipe, indices, pull_params, pairs, 0, 1, pull_bindings)",
        ),
        (
            "IndirectOnGraphicsPipeline",
            "RenderGraph.draw_indexed_indirect(pipe, indices, params, commands, 0, 1, triangle_bindings)",
        ),
        (
            "StencilFieldRemoved",
            "ResourcePlanner.graphics_pipeline(planner4, { name: \"stencil\", shader: BasicTriangle.shader, uniform: params, raster: { ..raster, stencil: Disabled } })",
        ),
    ] {
        let negative = generated.join(format!("{name}.roc"));
        fs::write(
            &negative,
            control
                .replace("RenderGraphNegative :=", &format!("{name} :="))
                .replace(control_line, &format!("checked = {misuse}")),
        )
        .unwrap();
        let checked = Command::new(roc)
            .arg("check")
            .arg(format!("--main={}", generated.join("main.roc").display()))
            .arg(&negative)
            .current_dir(std::env::temp_dir())
            .output()
            .expect("failed to execute roc check");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        assert!(
            !checked.status.success()
                && text.contains("type mismatch")
                && text.contains("1 error and 0 warnings"),
            "{name} should fail to typecheck with exactly one type mismatch:\n{text}"
        );
        fs::remove_file(negative).unwrap();
    }

    // The uniform slot type, shader kind, and binding wrappers are checked
    // statically.
    for (name, mismatch, expected) in [
        (
            "WrongUniformType",
            "graphics_slot(RocBlocks.shader, UniformSlot.new(0, RocTint.tint.schema, provenance))",
            "0",
        ),
        (
            "IndirectAsDirect",
            "graphics_slot(VertexPullingFloat3.shader, UniformSlot.new(0, VertexPullingFloat3.params.schema, provenance))",
            "0",
        ),
        (
            "WrongPointee",
            "(VertexPullingFloat3.PullParams.schema.extract_bindings)({ pairs: tail_binding, tails: tail_binding, wides: ImmutableBufferBinding.new(target) })",
            "[]",
        ),
    ] {
        let negative = generated.join(format!("{name}.roc"));
        fs::write(
            &negative,
            format!(
                "import pf.ShaderReflection exposing [GraphicsShader, ImmutableBufferBinding, UniformSlot]\nimport RocBlocks\nimport RocTint\nimport VertexPullingFloat3\n\n{name} := {{}}\n\ngraphics_slot : GraphicsShader(data, bindings, push), UniformSlot(data, bindings) -> U32\ngraphics_slot = |_shader, slot| slot.index()\n\nprovenance = {{ name: \"test\", digest: [] }}\n\ntarget = {{ buffer: {{ id: 0, provenance }}, slot: Current, offset: 0 }}\n\ntail_binding : ImmutableBufferBinding(VertexPullingFloat3.TailVertex)\ntail_binding = ImmutableBufferBinding.new(target)\n\nexpect {mismatch} == {expected}\n"
            ),
        )
        .unwrap();
        let checked = Command::new(roc)
            .arg("check")
            .arg(format!("--main={}", generated.join("main.roc").display()))
            .arg(&negative)
            .current_dir(std::env::temp_dir())
            .output()
            .expect("failed to execute roc check");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        assert!(
            !checked.status.success() && text.contains("type mismatch"),
            "{name} should fail to typecheck:\n{text}"
        );
        fs::remove_file(negative).unwrap();
    }

    let missing = compiled.join("basic_triangle.vert.spv");
    let saved = fs::read(&missing).unwrap();
    fs::remove_file(&missing).unwrap();
    // Check `BasicTriangle.roc`, which imports the SPIR-V file without combining its bytes
    // with a tag value. `ShaderAtlas.roc` puts those bytes in a record with a reflection
    // value containing tags; when the file is missing, Roc crashes on that record instead
    // of reporting the missing file: https://github.com/roc-lang/roc/issues/13676
    let missing_output = roc_test(roc, &generated, &generated.join("BasicTriangle.roc"));
    fs::write(&missing, saved).unwrap();
    assert!(!missing_output.status.success());
    let missing_error = format!(
        "{}{}",
        String::from_utf8_lossy(&missing_output.stdout),
        String::from_utf8_lossy(&missing_output.stderr)
    );
    assert!(
        missing_error.contains("file not found")
            && missing_error.contains("basic_triangle.vert.spv"),
        "{missing_error}"
    );

    let false_consumer = generated.join("FalseBytes.roc");
    let wrong_first = fs::read(&missing).unwrap()[0].wrapping_add(1);
    fs::write(
        &false_consumer,
        format!(
            "import ShaderAtlas\n\nFalseBytes := {{}}\n\nexpect List.first(ShaderAtlas.basic_triangle.stages.vertex) == Ok({wrong_first})\n"
        ),
    )
    .unwrap();
    run(
        Command::new(roc)
            .arg("check")
            .arg(format!("--main={}", generated.join("main.roc").display()))
            .arg(&false_consumer)
            .current_dir(std::env::temp_dir()),
        "false-byte consumer typecheck",
    );
    let false_output = roc_test(roc, &generated, &false_consumer);
    assert!(!false_output.status.success());
    let false_text = format!(
        "{}{}",
        String::from_utf8_lossy(&false_output.stdout),
        String::from_utf8_lossy(&false_output.stderr)
    );
    assert!(
        false_text.contains("Ran 1 test")
            && false_text.contains("1 failed")
            && false_text.contains("0 compiler errors"),
        "{false_text}"
    );

    let logical_project =
        std::env::temp_dir().join(format!("mltrs-roc-logical-{}", uuid::Uuid::new_v4()));
    let logical_source = logical_project.join("shaders/source");
    let logical_generated = logical_project.join("Generated");
    fs::create_dir_all(&logical_source).unwrap();
    fs::write(logical_project.join("main.roc"), "package [] {}\n").unwrap();
    copy_fixture("mltrs.slang", &logical_source);
    for name in [
        "handle_mixed.shader.slang",
        "std140_arrays.shader.slang",
        "std140_enums.shader.slang",
        "nested_pointer.shader.slang",
    ] {
        copy_fixture_from("alignment", name, &logical_source);
    }
    run(
        Command::new(env!("CARGO_BIN_EXE_mltrs"))
            .args(["shaders", "compile", "--crate-dir"])
            .arg(&logical_project)
            .current_dir(std::env::temp_dir()),
        "logical fixture generation",
    );
    run(
        Command::new(roc)
            .args(["fmt", "--check"])
            .arg(&logical_generated),
        "generated logical fixture format check",
    );
    copy_fixture_from("roc_codegen", "LogicalConsumer.roc", &logical_generated);
    write_app_main(&logical_generated);
    run(
        Command::new(roc)
            .args(["fmt", "--check"])
            .arg(logical_generated.join("LogicalConsumer.roc")),
        "logical consumer format check",
    );
    let logical = roc_test(
        roc,
        &logical_generated,
        &logical_generated.join("LogicalConsumer.roc"),
    );
    assert!(
        logical.status.success()
            && String::from_utf8_lossy(&logical.stdout).contains("All (10) tests passed"),
        "{}{}",
        String::from_utf8_lossy(&logical.stdout),
        String::from_utf8_lossy(&logical.stderr)
    );

    fs::remove_dir_all(logical_project).unwrap();
    fs::remove_dir_all(project).unwrap();
}
