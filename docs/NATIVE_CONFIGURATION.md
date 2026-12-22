# Signed native runtime configuration (GamePKG 0.5.0)

A dependency-free `core-v1` source game can declare `native_services = true`
and use the optional signed `native_runtime` manifest table. GamePKG validates
it when parsing the package and derives the same reviewed plan for Build and
Play. It is not a runtime request or an alternative executable admission path.
Packages that omit the table retain their existing layout, entry and graphics
behavior. The guest engine ABI version is unchanged.

## Opaque memory and reviewed workers

```toml
native_services = true
native_service_entry = "game_main"

[native_runtime]
workers = ["background_worker"]

[native_runtime.memory]
layout = "buffers-v1"
regions = [67108864, 67108864, 1048576, 1048576]
```

Place other top-level manifest keys before these tables, or use inline tables.
The example requests four independent host-owned read/write backing regions.
It does not describe an Xbox, guest addresses, device apertures or an entry into
legacy engine code. A port defines its own guest-address aliases and translates
its system behavior into GamePKG operations. Native backing addresses are chosen
by the host; games receive opaque window IDs through local operation 1.
Commit/protect/read/write/copy retain their checked service semantics.

`buffers-v1` accepts 1–32 ordered regions, each 64 KiB aligned and between 64 KiB
and 1 GiB, with a total at most 4 GiB. The region bytes, page accounting, task
stacks, mailbox, records and runtime bookkeeping must fit the package's signed
hard memory limit. GPU, audio and other service allocations retain their normal
signed accounting. The player's configured memory ceiling still applies.
Commit/protect granularity remains 4 KiB; backing reservations use the shared
64 KiB granularity on Linux and Windows. No creator-selectable native base address, executable permission or fixed-layout
escape is accepted.

Workers are ordered unique Rust function names, at most 256 entries. Each must
be a checked game function with signature `fn(u64) -> u64`; the host generates
typed wrappers after complete game-source admission. Wrong or missing symbols
fail compilation. Reserved names, keywords, injected expressions and duplicate
entries are rejected. Entry index is its position in this array. Existing
runtime limits remain 32 concurrent tasks and 1 MiB stacks, charged at startup.
Workers use the normal spawn/join/cancellation and confinement services.

## Finite graphics recipes

Use `native_runtime.graphics` instead of the legacy single-pipeline
`native_graphics` selector. The two choices are mutually exclusive. The old
vertex-color/textured profiles remain supported without manifest changes.

`graphics` requires `samples` (1, 2, 4 or 8) and an ordered `pipelines` array
of 1–256 definitions. Pipeline index is the corresponding game draw index.
Each definition contains:

* `vertex` and `fragment`: exact `{ source, entry, stage }` selectors from the
  manifest's declared signed `shaders` list. Every declaration must be used.
* `stride`, `attributes` (`format`, `offset`, `shaderLocation`),
  `uniform_bytes`, and `textures` (2D/cube view dimensions).
* Optional `blend` and `cull`, plus `depth_write` and `depth_compare`.
* Optional `raster` and `uniform_policy`, defaulting to the existing host
  raster state and opaque uniforms. Existing structured uniform validators
  continue enforcing their exact supported layouts.

Formats and render-state values use the existing WGPU 24 serde vocabulary.
Stride is 4-byte aligned, positive and at most 256 bytes; there are at most 16
unique, correctly aligned attributes within that stride and locations 0–15.
Uniform storage is 16-byte aligned, positive and at most 64 KiB; texture slots
are capped at eight. Unsupported raster states and non-finite depth bias are
rejected before preparation. Device-specific unsupported features fail safely
through existing GPU validation.

Shader sources and includes come only from the same authenticated package
snapshot as the checked game. The existing confined, pinned Slang preparation
path produces verified WGSL/SPIR-V. Packages do not supply compiled GPU
programs, host callbacks, unchecked native code or dynamically replace recipes.
Normal Build prepares every recipe and passes the verified payload into the
shared compatibility runtime. Normal Play installs those pipelines before the
game can request indexed draws or supported bounded state variants.

## Receipts, caches and verification

Memory-region order/sizes and the reviewed worker table are serialized into
`Plan`; the plan identity and exact equality are checked at launch. Shader
preparation identity and ordered pipeline identities include the compiled
programs, layout, samples and render state. The authenticated archive and source
tree bind the entire signed manifest. SDK identity includes this validation
code. Changing configuration, source, shaders, SDK or backend invalidates the
old cache. Existing publisher signatures, complete source checking, raw and
optimized object auditing, signed memory enforcement and OS confinement remain.

Maintainer checks:

```sh
cargo test --locked --features gui --lib native_config
cargo test --locked --features gui --lib native_configuration_receipt
cargo test --locked --features gui --lib signed_native_configuration_build_and_play -- --ignored --nocapture --test-threads=1
```

The last check uses an isolated signed package and normal native Build/Play.
It presents through pipeline 1 only after exact region discovery, checked
commit/write/read and worker spawn/join return 42. It requires the local pinned
Slang toolchain and an available Vulkan desktop. This verifies generic launcher
integration, not any port's menus, gameplay, input, sound or saves. Python is not
a player or game dependency.
