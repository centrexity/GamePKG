# Service-based WebAssembly (experimental desktop target)

GamePKG does not revive the retired Tick runtime. A package supplies one
`pub fn game_main()` and calls the same generated `gamepkg` Rust SDK for
native and WebAssembly. The game owns its loop; the host owns windows,
graphics, audio, input, timing and files.

A signed manifest opts in explicitly:

```toml
native_services = true
native_service_entry = "game_main"
runtime_targets = ["native", "wasm32"]
```

Existing packages are native-only by default. Old `game_tick`, `wasm`
and component/WASI launch paths remain disabled. There are no guest Cargo
dependencies. The compiler introduces the reviewed SDK only after source
admission and runs in a read-only, network-isolated Linux compiler namespace.

## Build and play

Install the Rust target if necessary:

```sh
rustup target add wasm32-unknown-unknown
gamepkg build com.gamepkg.wasm-service-demo --target wasm32
gamepkg build com.gamepkg.wasm-service-demo --target wasm32 --optimized
gamepkg run com.gamepkg.wasm-service-demo --target wasm32
gamepkg-gui --play com.gamepkg.wasm-service-demo --target wasm32
```

The game details page offers a WebAssembly menu for compatible installed
packages. The normal native Build and Play actions remain unchanged.
The included original Color Orbit recipe is in
`examples/good/wasm-service-demo`; package, sign and install it first.

The cache lives under the signed archive digest at
`builds/<digest>/service-wasm-v1/`. Separate Ed25519-authenticated build
receipts bind the module hash, signed tree, archive, current service SDK,
compiler version and optimization profile. The library checks receipts on
its existing background scanner; it never JIT-compiles modules to display
the library. Launch verifies the receipt and exact bytes before compiling
them in Wasmtime.

## Current qualification scope

- Linux x86-64 desktop player; Linux isolated source build.
- Single game thread, shared 2D services, signed native graphics pipeline
  preparation, host-scoped assets and saves, read-only ROM and original-data
  grants, and ordinary input/audio/timing through the existing ABI.
- One 32-bit memory, starting with a 64 MiB maximum at the minimum signed
  memory budget of 512 MiB. Additional signed memory raises the guest maximum
  up to 1 GiB, retaining the existing media/host reserves.
- Optimized builds use full LTO and Wasm SIMD128; ordinary builds use thin LTO
  and scalar SDK fallbacks. Graphics builds require the pinned Slang compiler.
- Only the byte-copying `gamepkg::gamepkg_port_call` import is allowed.
  No WASI, start function, shared memory, or alternate callable export.
  Every request and reply range is validated before host dispatch.
- Fuel bounds uninterrupted computation; accepted presentation or blocking waits renew the budget. Non-yielding service queries are bounded. Desktop games execute in a separate player process.
- Native workers/local memory regions, external file-picker grants, network,
  microphone, split-screen, Windows and browser support are not enabled.
  Signed graphics preparation and receipt tests do not by themselves qualify
  GPU rendering or the gameplay of any migrated port.

## Qualification

```sh
cargo test --all-features --lib port_host::wasm::tests
GAMEPKG_SLANG_ROOT=/path/to/pinned/slang cargo test --all-features --lib port_host::wasm::tests -- --include-ignored
cargo check --features gui --all-targets
cargo build --features gui --bins
GAMEPKG_TEST_BINARY_DIR="$PWD/target/debug" /usr/bin/python3 tests/wasm_service_gui.py
```

The ignored tests require the installed Rust target and working Linux compiler
namespaces (and pinned Slang for graphics). They sign, install and build
fixtures, exercise a service frame, compare ordinary and optimized ROM/data
grants, verify emitted SIMD instructions, and reject tampered module and
pipeline payloads.

The desktop integration test additionally needs Xvfb, Xlib, Pillow,
ImageMagick, xdotool and a hardware Vulkan device. It checks actual frame
colors and normal window close for both build profiles, then verifies a
tampered module cannot launch. CPU-only hosted CI cannot qualify rendering.
For drivers that cannot present on Xvfb, explicitly set
`GAMEPKG_TEST_USE_DISPLAY=1` to exercise the real X11 desktop instead.
