# Render graph

Last verified: 2026-10-24

## Purpose and dependencies

This crate owns graph behavior without a graphics stack. Renderer implements the
backend interfaces; graph does not depend on renderer, ash, vk-mem, SDL, or Slang.
`docs/render_graph.md` describes the public lifecycle and integration API.

## Contracts

- Keep `BindingResolver` and generated shader parameter interfaces concrete.
  Backend lookups resolve flight-slot addresses without exposing storage.
- ABI address and bindless wrappers have one nominal identity, owned here and
  reexported by renderer. Keep moved-type conversions here as well.
- `IndexedIndirectArgs` exposes values, not an ABI guarantee. Accept indirect
  nodes only for the backend's exact associated record through sealed recursive
  `CompatibleWith` bounds. Erased request and batch construction remains private.
- Retain upload staging as `MaybeUninit` bytes; do not read Rust padding as `u8`.
- Dynamic nodes (`runtime/dynamic.rs`) lower through
  `LowerCtx` and validate like typed nodes. Their constructors take typed
  pipeline keys so a draw call cannot name the wrong pipeline family.
- Plain-data graphs (`runtime/plain.rs`) ingest a `GraphDesc` directly. They
  run the same `validate`, then check every `PlainBindings` row against its
  declaration before compiling to `AssemblyProgram`s. Bindings are minted from
  typed slots and keys; indirect argument buffers only from `ImmutableSlot<I>`
  of the backend's exact record. Validation and assembly agree that resource
  fields are 8 bytes, and assembled blocks zero their padding.
- Prepared graphs retain backend resource ownership. Preparation rejects extent
  limits before allocation; partial failures preserve backend registration policy.
- Errors are typed eros unions (`src/error.rs`): one small `thiserror` type per
  failure kind, grouped per stage by `NewErrors`, `PrepareErrors<E>`,
  `PlanErrors`, and `GraphFrameErrors`. Backend failures stay opaque to the
  graph via each trait's associated error (`PreparationBackend::PrepareError`
  and `FrameBackend::Error`, both `eros::SendSyncError`). `PrepareError` is the
  last member of `PrepareErrors<E>`; `execute` returns `FrameBackend::Error`
  directly (submit errors unchanged, `GraphFrameErrors` via its `From` impl).
  Do not add anyhow or `AnyError` here.
- Frame submission applies writes after the flight-slot wait. Commit texture
  cursors once after successful submission, before presentation; a presentation
  error does not undo submitted state.

## Verification

Run `cargo test -p mltrs-render-graph` for logical, fake-backend, dependency-closure,
and doc tests. Renderer owns ABI/range and production submission-coordinator tests.
The renderer API compile harness tests exact backend compatibility and sealing;
`just sweep` verifies actual Vulkan recording and teardown. See `docs/testing.md`.
