set dotenv-load
set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# Example-specific recipes live in the example's own crate, alongside the
# scripts and assets they touch. Reach them as `just <example> <recipe>`, e.g.
# `just toon_link link-verify-p1`. just runs a submodule's recipes with the
# working directory set to that submodule's dir, which is what their relative
# paths assume.
mod depth_texture 'examples/depth_texture'
mod koch_curve 'examples/koch_curve'
mod sdf_2d 'examples/sdf_2d'
mod serenity_crt 'examples/serenity_crt'
mod space_invaders 'examples/space_invaders'
mod sprite_batch 'examples/sprite_batch'
mod suzanne 'examples/suzanne'
mod toon_link 'examples/toon_link'
mod viking_room 'examples/viking_room'
mod watercolor 'examples/watercolor'

# The roc platform is its own cargo workspace and needs roc on PATH, so it
# stays out of the workspace-wide recipes below. Reach it as
# `just roc-platform <recipe>`, e.g. `just roc-platform run`.
mod roc-platform 'roc-platform'


# list all available just recipes, including the per-example modules
_default:
    @ just --list --unsorted --list-submodules


# compiler/linter watch via bacon
check:
    bacon check-all


# run dev build with shader hot reload
[unix]
dev example="basic_triangle":
    cargo run -p {{example}}

# run dev build with shader hot reload
[windows]
dev example="basic_triangle":
    pwsh -Command { \
      . ./scripts/load-env.ps1; \
      cargo run -p {{example}}; \
    }


# run with shader printf and vk validation layers at 'info'
[unix]
shader-debug example="viking_room":
    RUST_LOG=info VK_LAYER_PRINTF_ONLY_PRESET=1 \
      cargo run -p {{example}}

# run with shader printf and vk validation layers at 'info'
[windows]
shader-debug example="viking_room":
    pwsh -Command { \
      . ./scripts/load-env.ps1; \
      $env:RUST_LOG='info'; \
      $env:VK_LAYER_PRINTF_ONLY_PRESET='1'; \
      cargo run -p {{example}}; \
    }

# run a release build (VKR_SHADER_HOT_RELOAD=1 turns on shader hot reload)
release example="basic_triangle": shaders
    cargo run --release -p {{example}}


# write precompiled shader bytecode, json metadata, and generated rust source to disk
[unix]
shaders example="all":
    #!/usr/bin/env bash
    set -euo pipefail
    if [ "{{example}}" = "all" ]; then
        for d in examples/*/; do cargo run -p mltrs-cli -- shaders compile --crate-dir "$d"; done
    else
        cargo run -p mltrs-cli -- shaders compile --crate-dir "examples/{{example}}"
    fi
    cargo fmt

# the examples with a `textures` recipe; add new ones here
examples_with_textures := "depth_texture koch_curve serenity_crt space_invaders sprite_batch suzanne viking_room"

# re-encode every example's source images to ktx2 (needs `cargo install ctt-cli`)
[unix]
textures:
    #!/usr/bin/env bash
    set -euo pipefail
    # NOTE the artifacts are committed, so this is only needed after changing a
    # source image -- it is deliberately not part of `just pre-commit`.
    for e in {{examples_with_textures}}; do just "$e" textures; done

# re-seed the examples and Roc platform with the cli's canonical engine slang module
[unix]
vendor-shaders:
    #!/usr/bin/env bash
    set -euo pipefail
    for d in examples/*/ roc-platform/examples/*/; do cargo run -p mltrs-cli -- shaders init --dir "$d/shaders/source" --force; done
    cargo fmt

# e.g. `just mltrs shaders compile --crate-dir examples/sdf_2d`
# run the mltrs cli directly, passing all arguments through
[unix]
mltrs *args:
    cargo run -p mltrs-cli -- {{args}}

# run the mltrs cli directly, passing all arguments through
[windows]
mltrs *args:
    pwsh -Command { \
      . ./scripts/load-env.ps1; \
      cargo run -p mltrs-cli -- {{args}}; \
    }

# write precompiled shader bytecode, json metadata, and generated rust source to disk
[windows]
shaders example="all":
    pwsh -Command { \
      . ./scripts/load-env.ps1; \
      if ('{{example}}' -eq 'all') { \
        Get-ChildItem -Directory examples | ForEach-Object { cargo run -p mltrs-cli -- shaders compile --crate-dir $_.FullName }; \
      } else { \
        cargo run -p mltrs-cli -- shaders compile --crate-dir "examples/{{example}}"; \
      } \
      cargo fmt; \
    }

# NOTE build and run are separate on purpose. `timeout N cargo run` times the
# compile as well as the run, so on a cold build the timeout expires during
# compilation and the example never starts -- with no output to say so.
#
# build one example, then run it for a few seconds and exit
[unix]
watch example="basic_triangle" seconds="5":
    cargo build -p {{example}}
    timeout --preserve-status -k 5 -s TERM {{seconds}} ./target/debug/{{example}}

# NOTE renderdoc must start the process to inject its layer, so this runs the
# built binary directly rather than `cargo run`.
# NOTE renderdoc hooks xlib/XCB windows only, so the app must run under
# X11 (XWayland on a wayland session). SDL_VIDEO_DRIVER overrides the
# in-app driver order.
#
# build one example, then launch it under renderdoc; press F12 in the app to capture
[linux]
renderdoc-capture example="basic_triangle":
    cargo build -p {{example}}
    SDL_VIDEO_DRIVER=x11 renderdoccmd capture --wait-for-exit --working-dir "{{justfile_directory()}}" \
      --capture-file "{{justfile_directory()}}/target/renderdoc/{{example}}" \
      ./target/debug/{{example}}

# open the newest renderdoc capture for one example in qrenderdoc
[unix]
renderdoc-view example="basic_triangle":
    #!/usr/bin/env bash
    set -euo pipefail
    shopt -s nullglob
    captures=(target/renderdoc/{{example}}_frame*.rdc)
    if [ ${#captures[@]} -eq 0 ]; then
        echo "no captures for {{example}} in target/renderdoc; run \`just renderdoc {{example}}\` first" >&2
        exit 1
    fi
    qrenderdoc "$(ls -t "${captures[@]}" | head -n 1)"


# run the real-Roc shader-codegen and platform render graph gates; excluded from test, run by pre-commit when `roc` is on PATH
[unix]
roc-codegen-test roc="roc":
    #!/usr/bin/env bash
    set -euo pipefail
    selected="$(command -v {{quote(roc)}} || true)"
    if [ -z "$selected" ]; then
        echo "Roc compiler not found: {{roc}}" >&2
        exit 1
    fi
    selected="$(realpath "$selected")"
    shim_dir="$(mktemp -d)"
    trap 'rm -rf "$shim_dir"' EXIT
    ln -s "$selected" "$shim_dir/roc"
    PATH="$shim_dir:$PATH" cargo test -p mltrs-cli --test roc_codegen -- --ignored --nocapture
    PATH="$shim_dir:$PATH" cargo test -p mltrs-cli --lib emitted_all_variant_reflection_passes_real_roc -- --ignored --nocapture
    PATH="$shim_dir:$PATH" {{just_executable()}} roc-platform roc-test

# run the real-Roc gate when `roc` is on PATH; skip with a message otherwise
[unix]
_roc-codegen-test-if-available:
    #!/usr/bin/env bash
    set -euo pipefail
    if command -v roc >/dev/null 2>&1; then
        {{just_executable()}} roc-codegen-test
    else
        echo "pre-commit: roc not on PATH -- skipping roc-codegen-test"
    fi

# check GPU readback and run every example headlessly, failing on Vulkan validation output
[unix]
sweep *examples:
    ./scripts/headless-sweep.sh {{examples}}

# check that the sweep still detects an injected validation fault
[unix]
sweep-self-test:
    ./scripts/headless-sweep.sh --self-test


# check that generated shader output in the working tree is fresh, then run all unit tests
[unix]
test: check-generated
    INSTA_UPDATE=no cargo test --workspace

# run all unit tests
[windows]
test:
    INSTA_UPDATE=no cargo test --workspace

# git pathspecs for every tree managed by `mltrs shaders compile`; the Roc
# platform host's `src/generated`, `src/generated.rs`, and `shaders/compiled`
# are appended when `roc-platform/src/generated` exists
generated_pathspecs := "'examples/*/shaders/compiled/*' 'examples/*/src/generated/*' 'examples/*/src/generated.rs' 'roc-platform/examples/*/shaders/compiled/*' 'roc-platform/examples/*/Generated/*'"

# regenerate Roc example shader modules, plus the Roc platform host's Rust bindings when present
[unix]
_roc-shaders:
    #!/usr/bin/env bash
    set -euo pipefail
    "{{just_executable()}}" roc-platform roc-shaders
    if [ -d roc-platform/src/generated ]; then
        cargo run -p mltrs-cli -- shaders compile --crate-dir roc-platform --language rust
        rustfmt --edition 2024 roc-platform/src/generated.rs
    fi

# regenerate every managed tree and fail with a file list if any generated file changes
[unix]
check-generated:
    #!/usr/bin/env bash
    set -euo pipefail
    pathspecs=({{generated_pathspecs}})
    if [ -d roc-platform/src/generated ]; then
        pathspecs+=('roc-platform/src/generated/*' 'roc-platform/src/generated.rs' 'roc-platform/shaders/compiled/*')
    fi
    # NOTE Snapshot the working tree's generated files into a temporary index
    # so regeneration is compared against the files on disk (committed or not)
    # without touching the real index.
    snapshot="$(mktemp -d)"
    trap 'rm -rf "$snapshot"' EXIT
    snapshot_git() { GIT_INDEX_FILE="$snapshot/index" git "$@"; }
    snapshot_git read-tree HEAD
    # NOTE `git add` fails if a pathspec matches no files, so stage only
    # pathspecs with at least one tracked or untracked match.
    for p in "${pathspecs[@]}"; do
        if [ -n "$(snapshot_git ls-files --cached --others --exclude-standard -- "$p")" ]; then
            snapshot_git add -A -- "$p"
        fi
    done
    # NOTE Invoke the CLI directly instead of `just shaders`, whose `cargo fmt`
    # step would reformat unrelated files; format only the generated Rust files.
    for d in examples/*/; do
        cargo run -q -p mltrs-cli -- shaders compile --crate-dir "$d"
    done
    rustfmt --edition 2024 examples/*/src/generated.rs
    "{{just_executable()}}" _roc-shaders
    modified="$(snapshot_git diff --name-status -- "${pathspecs[@]}")"
    added="$(snapshot_git ls-files --others --exclude-standard -- "${pathspecs[@]}" | sed $'s/^/A\t/')"
    changed="${modified}${modified:+${added:+$'\n'}}${added}"
    if [ -n "$changed" ]; then
        echo "check-generated: regenerating shaders changed these generated files:" >&2
        echo "$changed" >&2
        echo "check-generated: the regenerated output is left in place; review and commit it" >&2
        exit 1
    fi
    echo "check-generated: generated shader output is fresh"

# run the unit tests of the given packages
[unix]
test-crates +crates:
    #!/usr/bin/env bash
    set -euo pipefail
    packages=()
    for crate in {{crates}}; do
        packages+=(-p "$crate")
    done
    INSTA_UPDATE=no cargo test "${packages[@]}"

# run and review snapshot tests interactively
[unix] # currently broken on windows, see build_tasks.rs
insta:
    cargo insta test --workspace --review


# lint in debug and release, with warnings denied
# NOTE --all-targets is required to cover examples, benches and test cfg code;
# plain `cargo clippy` checks the lib and bins only, so example-only breakage
# slips through (same trap applies to `cargo check`)
lint:
    cargo clippy --workspace --all-targets -- -D warnings
    cargo clippy --workspace --all-targets --release -- -D warnings


# remove the build output of the workspace and the Roc platform
clean:
    cargo clean
    {{just_executable()}} roc-platform clean


# set up git pre-commit hook
[unix]
setup-precommit:
    cp scripts/pre-commit.sh .git/hooks/pre-commit
    chmod +x .git/hooks/pre-commit

# git pre-commit hook; scripts/pre-commit-checks.rs selects the recipes to run
[unix]
pre-commit:
    #!/usr/bin/env bash
    set -euo pipefail
    set -f
    graph=$(just _workspace-graph)
    # NOTE -z so paths with spaces/unicode arrive verbatim rather than quoted
    recipes=$(git diff --cached --name-only --no-renames -z | MLTRS_WORKSPACE_GRAPH="$graph" ./scripts/pre-commit-checks.rs)
    just ${recipes:?pre-commit-checks.rs selected no recipes}

# used by the pre-commit hook to calculate dependent tests
# workspace packages with their directories and in-workspace dependencies, as JSON
[unix]
_workspace-graph:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo metadata --format-version 1 --no-deps | jq -c '
        .workspace_root as $root
        | [.packages[] | {
            name,
            dir: (.manifest_path | ltrimstr($root + "/") | rtrimstr("/Cargo.toml")),
            dependencies: [.dependencies[] | select(.path != null) | .name]
        }]'

[unix]
_pre-commit-skip:
    @echo "pre-commit: staged paths need no checks"

# compile shaders for every Rust and Roc example and stage the generated files
[unix]
_pre-commit-shaders: shaders _roc-shaders
    #!/usr/bin/env bash
    set -euo pipefail
    pathspecs=({{generated_pathspecs}})
    if [ -d roc-platform/src/generated ]; then
        pathspecs+=('roc-platform/src/generated/*' 'roc-platform/src/generated.rs' 'roc-platform/shaders/compiled/*')
    fi
    git add -- "${pathspecs[@]}"
