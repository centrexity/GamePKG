# Runtime regression migration

GamePKG 0.5.0 removes the tick executor. Prior browser export, WIT gameplay, Windows WSL compiler exchange and 32-bit Linux desktop playback fixture commands are no longer product execution targets. Their historical source and Git revisions remain available. CI now schedules the supported game_main service contracts, native source/object admission, signed optional Linux Wasm builds and the extracted native distribution. These tests are not a claim that historical browser/GUI-specific scenarios have been reproduced. Hardware player checks require a real supported GPU; Windows native and cross-target gates remain separate.

## Replaced CI checks

- Muted music clocks and unavailable audio devices in real game windows: Host music pause, mute and clocks.
- Recorded-effect game windows in Vulkan and OpenGL: Recorded effect assets and playback cache.
- Verified isolated compiler worker exchange: Reject retired compiler exchange and unsupported entrypoints.
- Playable source build integration: Main service execution, frame output and entry admission.
- Signed play history and achievement integration: Signed play history and committed achievements.
- Multiple ROMs and integrity repair: ROM manifests, large-offset service reads and signed integrity.
- Restore shared assets from verified store bundles: Verified store recovery and asset integrity.
- Reject special and oversized files without blocking: Reject invalid and nonregular paths with bounded scoped reads.
- Signed WIT component integration: Reject retired component ABI and validate main service imports.
- Compiler output limits and cache preservation: Compiler resource bounds, diagnostics and rejected cache publication.
- Dependency-free game APIs: Dependency-free source and module composition.
- Injected host API policy and both runtime profiles: Injected service imports and source admission.
- Slang texture and audio host APIs with both profiles and permission denial: Service image and audio permission, memory and resource validation.
- Shared assets and HTTPS store transfer: Signed shared assets, catalog and store validation.
- Guest asset integration: Game service assets, scoped grants and retained images.
- User ROM integration: Bounded ROM service and positional read contract.
- Scoped save integration: Atomic capability-relative saves.
- Pinned shader integration: Signed raster preparation and confined Slang include denial.
- Guest drawing integration: Main service drawing and resource admission.
- Wrapped Slang PNG/RGBA rendering pixels: Signed pipeline admission and retained texture bounds.
- Verify library Wasm build, play, return, and rebuild: Desktop library build and play admission (headless).
- Verify standalone game window close and progress: Main service window observations and close transactions.
- Unlock achievements through normal desktop gameplay: Service achievement persistence (headless).
- Restore shared assets through the desktop library: Verified store recovery and asset integrity.
- Remember per-game ROM paths across app restarts: Remembered ROM identities and guarded desktop selections.
- Named multiple ROM desktop playback: Desktop ROM selection and play prerequisites (headless).
- Verify responsive high-contrast library appearance: Current library filtering and title-search unit checks.
- Verify RGBA sprite pixels and transparency in both runtimes: Resource snapshots, RGBA pixels and image bounds.
- Verify packaged and shared PNG sprite rendering: Resource snapshots, RGBA pixels and image bounds.
- Match game RGBA blending to SDL in Vulkan and OpenGL: Encoded RGBA color reference vectors.
- Match opaque linear sprite sampling to SDL: Native filtered sprite renderer unit vectors.
- Verify fresh game frames in desktop and browser players: Fresh frames and checked service presentation.
- Verify WGSL shader rendering in both runtimes: Signed pipeline admission and retained texture bounds.
- Verify SPIR-V shader rendering in both runtimes: Signed pipeline admission and retained texture bounds.
- Verify compiled package shaders in the GUI: Signed pipeline admission and retained texture bounds.
- Verify WIT component shader passes: Signed pipeline admission and retained texture bounds.
- Verify bounded shader textures in both runtimes: Signed pipeline admission and retained texture bounds.
- Verify translated shader textures in both runtimes: Signed pipeline admission and retained texture bounds.

The retired scripts are historical reference only. Independent browser audio companion and metadata/library UI checks remain.
