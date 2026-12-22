# Build a transparent GamePKG game

Games use host-supplied `gamepkg::` functions and have no Cargo dependencies. The host injects these bindings after checking every packaged source file.

Native port maintainers: use the [shared port services](PORT_SERVICES.md) for controllers, keyboard, mouse, touchscreen, windows, graphics, audio, files and networking. Game code must not call SDL or OS APIs directly. Unmigrated built-in/native profiles are blocked from build and play, including cached builds. Source inspection and package management remain available. Port migration and app-side admission tests are required before enabling a profile. The service contract documents the checked build, the game-owned process and window, and the task and memory APIs.

Start with `examples/minimal` or `examples/good/input-game` in the source repository. GamePKG is the format and player: creators choose where to host their own packages. Players inspect your source and permissions before approving your key.

## Creator checklist

1. Write `source/src/lib.rs` with `pub fn game_main()`. The game owns its main loop, samples input through services, presents frames and exits when the host window closes. The old tick ABI is retired. Use direct function calls and checked source modules. The host adds the runtime bindings and export wrapper; do not add your own imports or export attributes.
2. Set a unique game ID, semantic version, `native_services = true`, and source lockfile hash in `manifest.toml`. Declare only the permissions you need, recommended memory, and hard memory limits. Players choose execution deadlines in Settings. Use `network = false` for offline games or `network = true` to enable internet and local-network access. No endpoint allowlist is required.
3. Put assets under `assets/`, Slang source under `shaders/`, and include a thumbnail, license and credits. Paths must be portable relative paths with forward slashes, no traversal, device names or symlinks.
4. Declare no Cargo dependencies. Include a root-only `source/Cargo.lock` and put its SHA-256 in `lockfile_sha256`. Do not vendor dependency replacements into your package.
5. If your game requires ROM files, declare each requirement in the manifest. Players select their own files; read only those ROMs through `gamepkg::rom_count`, `rom_size_at` and `rom_read_at`. Do not fetch ROMs or ask for access to their folders.
6. Use `gamepkg` host functions for assets, saves, drawing, audio and achievements. Keep numbers portable: fixed-width serialized values and qualified conversions such as `u32::to_le_bytes(value)`. `usize` is for internal indexing, not stored data.
7. Pack, verify, install, build and play locally before publishing. Test missing assets, absent ROMs, denied permissions, corrupt saves, resource limits and both new and held input. For optional service WebAssembly, declare `runtime_targets = ["native", "wasm32"]` and test both targets.
8. Keep your private signing key outside the package and backed up. Publish your signed package at your chosen URL. An optional `update_url` points to the next signed package; updates retain your game ID and creator key and increase the version. Players need no private key or Python.

## No guest crates

Cargo dependencies are forbidden, including `gamepkg-*`, renamed, optional, Git, path, build, development and target-specific dependencies. Workspace, patch, replace and feature sections are rejected. The lockfile must contain exactly the root package name and version, with no dependencies, source or checksum. An empty `[dependencies]` table is optional. Copy the Cargo files from `examples/minimal` and change both root identities together.

The player has no dependency approval setting or command. Legacy approval settings are ignored and removed on save. This policy applies during packing, verification, installation and building, even to correctly signed packages. Host dependencies are reviewed separately as part of GamePKG itself.

Reviewed engine profiles are host features, not a way to approve game crates.
Each profile accepts only its exact host-pinned source kit and launcher;
additional package source, build scripts and replacement assets are rejected.
A game author cannot opt arbitrary code into this exception by copying a
profile name or supplying a digest in the manifest. Engine ports and their
source kits are owned by the separate Ports checkout; GamePKG core only
provides the signed manifest and host service contract.

### Minimal Cargo files

`source/Cargo.toml`:

```toml
[package]
name = "my-game"
version = "0.1.0"
edition = "2021"
build = false

[lib]
path = "src/lib.rs"
```

`source/Cargo.lock`:

```toml
version = 4

[[package]]
name = "my-game"
version = "0.1.0"
```

Keep the name and version identical in both Cargo files. Hash the exact lockfile bytes for the manifest's `lockfile_sha256`. Do not add dependencies or `extern crate` declarations. Call `gamepkg::` directly: it is a host-injected module, not a crate to install, download or list in Cargo.toml. Rust's built-in standard library remains subject to the source restrictions below; it does not grant filesystem or network access.

## Game-owned loop

The examples use the optional shared 2D helpers `frame_begin`, `frame_input`,
`draw_clear`, `draw_rect`, `frame_present`, and `frame_wait`. These helpers
do not dispatch game code: the guest retains its state and calls them explicitly.
For new graphics, file, audio and device code, consult the
[service ABI](PORT_SERVICES.md) and [service Wasm target](WASM_SERVICES.md).

The older tick-era API references below are retained for migration reference,
not as a supported executable runtime. In particular, old component builds,
per-tick save rollback and browser exports must not be relied on by new games.

## Scoped host functions (migration reference)

Use `gamepkg::asset_read` for package-relative assets, `rom_count`, `rom_size_at` and `rom_read_at` for player-selected ROMs, and `save_size`, `save_read` and `save_write` for the game's save blob. They never open arbitrary host files.

For large saves, published 0.1.29 hosts and newer also provide
`gamepkg::save_chunk(offset, total, bytes)`. Start at offset zero, send consecutive
chunks of at most 65,536 bytes and finish the declared total within the same
tick. The total cannot exceed 1,048,576 bytes. The host keeps the old save until
the complete replacement arrives; partial sequences expire before the next
tick. Completed writes retain normal successful-tick persistence and rollback.
This lets a game serialize through a small reusable buffer. Browser chunked and
whole-blob writes share the existing 1 MiB per-tick transfer budget. This API
requires rebuilding the host from current source.

Use `gamepkg::random_u64()` for a fresh 64-bit random value supplied by the host.
It needs no additional permission and exposes no device, clock, filesystem or
host identity. Native, core-Wasm and component-Wasm hosts use OS randomness;
browser exports use `crypto.getRandomValues`. If entropy is unavailable the
call fails rather than returning a fixed seed. Calls remain subject to normal
tick deadlines and native RPC limits. For a uniform choice among `n` outcomes,
use rejection sampling before taking a remainder; `% n` alone can introduce bias.
This API requires the updated source host; older release binaries may not expose it.

Use `gamepkg::input_events()` for ordered pointer, physical keyboard and committed
text events. It returns `None` when the signed `input` permission is denied and
`Some(Vec<InputEvent>)` otherwise. The simple `game_tick` action-button mask
continues to work for keyboard, controller and touch actions. This API requires
the updated source host.

`gamepkg::window_size()` returns `Option<[u32; 2]>` containing the actual physical
client-area width and height of the game's own desktop window. It requires signed
`input` permission and remains stable between host observations. Unavailable,
minimized, headless, embedded-library and browser contexts return `None`; denied
input and closed games also return `None`. This is measured state, including
external resizing and fullscreen changes, rather than a predicted preset. It
does not resize the window. Dimensions outside the 16-bit wire representation
are unavailable, not clamped. Generated native/core/component bindings require
the updated host; hosts older than 0.1.29 lack this call.

Published 0.1.31 desktop hosts also provide:

- `window_vsync_preference()` reads the committed `Option<bool>` presentation
  preference for the next game-window launch. It requires signed input and a
  desktop host with readable persistent game-window settings. Other contexts
  return `None`. Reads have no side effects or fresh-action requirement and do
  not predict a change staged during the current tick.
- `window_set_vsync(enabled)` requests the next-launch preference with a fresh
  user action. A successful tick commits the request; a failed tick discards it.
  Restart the game to apply it. Preferences are scoped by game, creator and
  library, and default to enabled for older window records.
- `window_presentation_mode()` reads the committed vendor-neutral presentation
  preference as `Fixed`, `Adaptive`, or `Uncapped`. `Adaptive` requests a
  variable-refresh-compatible mode when the host and display support one; it
  never names a display vendor or driver.
- `window_set_presentation_mode(mode)` stages the same next-launch preference
  with a fresh user action. It commits only on a successful tick.
  OpenGL configures its swap interval; Vulkan selects FIFO for fixed,
  FifoRelaxed/AutoVsync fallback for adaptive, and AutoNoVsync for uncapped.
  Desktop game windows load the saved mode before the first tick and save a
  committed change for later launches; native compatibility windows also apply
  a committed change to the live Vulkan surface.
  Drivers and compositors control final presentation; Vulkan can fall back to a
  supported mode. Browser and headless hosts offer no desktop presentation
  preference.

Typical port use keeps the existing menu gesture and avoids vendor names:

```rust
let mut adaptive =
    gamepkg::window_presentation_mode() == Some(gamepkg::PresentationMode::Adaptive);
// Show `adaptive` in the game's settings menu. Only write from the fresh
// action that accepts the menu choice, never from a held button or every tick.
if menu_accepts_adaptive {
    if gamepkg::window_set_presentation_mode(gamepkg::PresentationMode::Adaptive) {
        adaptive = true;
    }
}
```

A native compatibility window applies the committed mode immediately and saves
it for the next launch. The legacy `window_set_vsync(true/false)` helpers still
work but narrow the choice to `Fixed`/`Uncapped`; use the presentation helpers
for adaptive presentation.
- `window_preview_active()` reads whether a permitted, committed host preview is
  outstanding. It does not predict a start, Keep, Revert or close staged during
  the current tick. The host's expiry is visible on the tick it occurs. Reads
  have no side effects, require no fresh action, and still obey execution
  deadlines. Browser/default headless runs have no active preview.
- `window_preview_size(width, height)` starts one pending physical-size preview.
  It requires signed input permission, a fresh action, an actual size observation
  and a known windowed state. Requests accept widths 320–10,000 and heights
  240–10,000 pixels; these request bounds do not change the renderer-limit setting.
  A request matching the observed size, or a second outstanding preview, returns
  `false`. The operating system may constrain the applied size; read
  `window_size()` for the actual result.
- `window_keep_size()` confirms a pending preview with a fresh user action.
- `window_revert_size()` restores only the size recorded by the host before that
  preview. It needs no fresh action, so a game's confirmation timer can cancel
  safely. It cannot supply a new arbitrary size.

These correspond to operations 5 (packed low/high-16-bit width/height), 7 (Keep,
value 0) and 6 (Revert, value 0) on `window_control`. Operation 8 with value 0 is
its read-only committed-preview query. Guest-requested changes still
require successful tick/checkpoint commit. The host additionally counts 300
subsequent attempted ticks and reverts on the following tick if the preview
remains unconfirmed; failed later ticks do not reset this host fallback. Closing
also cancels an outstanding preview. Unconfirmed geometry is excluded from saved
window preferences, and restored geometry waits for physical acknowledgement.
Browser, headless and embedded-library hosts reject previews. Normal and
maximized desktop preview flows are verified on Linux: cancel/timeout restores
maximization and the prior normal bounds, while Keep records the confirmed normal
geometry. Restoration waits for normal-size acknowledgement before maximizing.
For normal-origin previews, entering fullscreen preserves the actual fullscreen
flag across expiry/close/reopen. Keep in fullscreen saves the last windowed
geometry and mode, rather than monitor dimensions. An expired/reverted normal
size waits for fullscreen exit before being applied. Fullscreen pixels cannot
acknowledge a normal-size restore. A fullscreen entry queued with a preview waits
for its geometry; fullscreen exit remains available during deferred restoration.
Linux native/core/component checks cover these flows at 100%/150% UI scaling.
More complex maximized/fullscreen combinations, monitor-clamp/hotplug edges,
native-DPI and other-platform behavior remain under qualification. The original
Desktop game Settings menus can use these APIs for resolution choices and
Keep/Revert confirmation. The host remains authoritative
for expiry and actual geometry. Browser/headless hosts offer no desktop size
selection; fullscreen users return to windowed mode before choosing a size.

`gamepkg::window_control(operation, value)` requests changes to the game's own
window and requires signed `input` permission. Operations 0 and 1 accept 0/1 to
set cursor visibility and absolute cursor confinement respectively. Operation 2
with value 0 toggles actual fullscreen; operation 3 with value 0 closes the game.
Operation 4 with value 0 requests opening the signed manifest's `homepage` in
the user's browser. No URL or process arguments are accepted from the game. It
requires a declared HTTPS homepage (or a valid v3 onion HTTP/HTTPS URL), a fresh
action and signed input permission; at most one homepage request is accepted per
tick. Desktop game windows and browser exports consume committed requests once.
Browser tabs use `noopener,noreferrer` and require active browser user activation;
unfocused or file-dialog-blocked requests are discarded. Headless runs do not
open a browser. Older released hosts reject this new operation; rebuild from
current source to use it.
Operation 9 reads the committed desktop VSync preference: value 0 tests
availability and value 1 reads enabled. Operation 10 requests disabled/enabled
with value 0/1 and a fresh user action. Operation 11 reads the committed
vendor-neutral presentation mode: value 0 tests availability, 1 fixed, 2
adaptive, 3 uncapped. Operation 12 requests a presentation mode 0=fixed,
1=adaptive, 2=uncapped. These operations back the typed helpers above and are
unavailable to browser/headless hosts. Generated native Rust and C bindings
expose the same `window_vsync_preference()`, `window_set_vsync(enabled)`,
`window_presentation_mode()` and `window_set_presentation_mode(mode)` helpers
through the GamePKG compatibility layer,
using the checked tick service rather than a window or graphics handle.
Fullscreen, close and homepage requests require a fresh key, pointer, controller or touch action;
held buttons and repeated keys do not qualify. The return value means the host
accepted the request, not that the operating system fulfilled it. Requests commit
only after a successful tick and persistence. Browser workers stage window
requests and new file-picker jobs until the player acknowledges that frame's
save/history writes. A denied acknowledgement rolls those requests back; they
are not replayed after storage recovers. Frame serials and restart generations
prevent late acknowledgements from committing another frame. A fresh fullscreen,
close or homepage action is needed after a rejected request. This is request
rollback, not atomic multi-record storage or rollback of guest memory.

`gamepkg::window_fullscreen()` returns `Some(true)` or `Some(false)` for the host's latest observation of this game's own window, or `None` when no observation is available, input permission is denied, or the game has closed. Reads need no fresh input gesture and remain stable during a tick. Use this value for fullscreen captions; accepting a toggle request does not establish that fullscreen changed. Keep the last confirmed state while observation is unavailable. The native window controller keeps a pending toggle until the current mode is known; unavailable does not imply windowed. Native/core/component and browser bindings expose the same result without native handles or access to other windows. Browsers observe their game canvas's DOM fullscreen state, including external exits.

Focus loss, file dialogs and Ctrl+Alt+Escape release the pointer. Click the game
to resume capture after emergency release. Desktop absolute confinement preserves
pointer position. Browsers use pointer lock with a bounded virtual canvas position
and may require the displayed Capture pointer or Enter fullscreen button because
of browser gesture restrictions. Escape releases browser capture and reaches the
game once. Close cancels pending file selection. These APIs require the updated
source host and are unavailable in older release binaries.

Each `InputEvent` has `kind: u32`, `x: f32`, `y: f32`, and `code: u32`:

| Kind | Meaning | Coordinates and code |
| --- | --- | --- |
| 0 | Focus/overflow reset | Release held keys and buttons; zero fields |
| 1 | Pointer moved | Position in the 640×480 game canvas; code is held buttons |
| 2 / 3 | Pointer button down / up | Canvas position; code identifies one button |
| 4 | Wheel | Signed deltas; code 0 = lines, 1 = pixels, 2 = pages |
| 5 / 6 | Physical key down / up | Zero coordinates; SDL scancode 1–511; down bit 16 marks repeat |
| 7 | Committed text | Zero coordinates; code is one Unicode scalar, excluding NUL |
| 8 | Pointer left/cancelled | Release pointer buttons; zero fields |
| 9 / 10 | Logical key down / up | Zero coordinates; Unicode or SDL named-key code; down bit 31 marks repeat |

Pointer button bits are left 1, right 2, middle 4, back 8 and forward 16.
Logical keys preserve the keyboard layout, with ASCII shortcut letters folded to
lowercase. Named keys use `0x40000000 | scancode`, except Space 32, Enter 13,
Escape 27, Tab 9, Backspace 8 and Delete 127. Committed text preserves case.
Logical keys and committed text follow physical keys in event order. Preedit text and typing
outside the focused game surface are excluded. Unknown browser physical keys
are omitted. Initial OS lock/modifier state, native IME activation and full native touch equivalence
still need further work.

At most 2,048 events (32 KiB) are queued. Overflow resets held input. Reads
consume queued events, and unread events expire at the next tick. Coordinates,
Unicode, button codes and wire lengths are validated by the host. Core,
component, native and browser bindings use the same fixed-width little-endian
records internally; game source uses the typed helper and never device handles.
No new filesystem, network, window-creation or Cargo dependency access is granted.

Use `gamepkg::draw_clear`, `draw_rect`, `draw_circle` and `draw_asset_image` for the host-owned viewport. Games cannot create windows or obtain GPU handles. `gamepkg::network_request(url, output)` performs an asynchronous, bounded HTTPS GET only when the signed manifest enables networking. TCP and UDP use the same host-controlled network service. See [networking](https://github.com/centrexity/GamePKG/blob/main/docs/NETWORKING.md).

`gamepkg::draw_asset_image_linear(path, x, y, width, height)` draws a package PNG with linear filtering when smooth scaling matches the original art. `draw_asset_image` uses nearest-neighbor filtering. Paths are relative to virtual `assets/`, for example `"heart.png"`, never an OS path. Both helpers share all texture, command and per-frame image limits; repeated cached draws still count fully. By default, native/Wasm retain up to 32 immutable decoded asset images within a shared 1 MiB pixel budget per instance, with least-recently-used eviction and paths capped at 1,024 bytes. Every draw still spends its full frame budget. The linear helper requires host 0.1.29 or newer; older published binaries do not provide it.

Native linear sprite sampling interpolates premultiplied encoded RGB bytes using host-owned textures, separately from UI rendering. Browser linear sprites use a host-owned WebGL 2 sampler with the same single-level bilinear filter and encoded-byte premultiplication. Browser Canvas2D minification is not used for these sprites because it can change downscaled artwork. A browser lacking WebGL 2 reports failure explicitly. `gamepkg::draw_asset_image_linear_straight(path, x, y, width, height)` instead interpolates straight RGB and alpha before multiplying sampled RGB by sampled alpha, as needed by engines using straight-alpha textures. It shares the same path checks, immutable cache, source bounds and full per-draw budget charges. Browser export preserves nonopaque PNG RGBA bytes, including hidden RGB at zero alpha, in bounded precise-image metadata; those decoded bytes count against the selected export limit (32 MiB by default). These helpers require the published 0.1.29 host or newer. Filtered sprite coverage follows SDL pixel-center edges while UV coordinates preserve the original sampling rectangle.

`gamepkg::frame_time_us()` returns relative monotonic microseconds sampled once at the start of each tick. The first tick is zero. Every read during that tick returns the same value; each game/session starts a separate clock. It exposes no calendar time and cannot be used to wait within a tick. Time and memory limits still apply. Native, core/component Wasm and browser players support it in the published 0.1.29 host or newer.

Each tick supplies a fresh frame. With no `draw_clear` call, the viewport uses opaque dark RGB `#10171d`. A clear color with alpha below 255 is composited against opaque black for that frame, including a fully transparent clear. Redraw every visible primitive each tick; earlier frames do not supply retained pixels. Native and browser players use the same rule.

`gamepkg::draw_clip(x, y, width, height)` replaces the current drawing clip within the 640×480 logical canvas. Coordinates and dimensions must be finite and nonnegative, and the rectangle must fit the canvas; an empty rectangle draws nothing. `draw_clip_reset()` restores the full canvas. Both return whether the command was accepted and count toward the 1,024-command frame limit. Clips apply to shapes, images and shaders, reset each tick, and do not reduce image-transfer charges. `draw_clear` discards preceding drawing and clipping commands without refunding transferred image bytes. These APIs require the published 0.1.29 host or newer.

`gamepkg::draw_image_linear(x, y, width, height, pixel_width, pixel_height, pixels)` draws generated RGBA pixels with linear filtering. It uses the same 512×512 source-image bounds, guest-memory validation, per-frame command limit and cumulative image-transfer budget (8 MiB by default; 32 MiB with `large-images-v1`) as `draw_image`. Both return whether the command was accepted. Native, core/component Wasm and browser players support it in the published 0.1.29 host or newer.

Game rectangles use measured SDL/OpenGL pixel-center coverage: the left and lower edge are included at exact pixel-center ties. Native rendering accounts for the viewport origin and physical DPI before snapping coverage; the browser snaps rectangle coverage before filling, avoiding Canvas edge antialiasing. This applies only to game drawing, independently of app UI styling. Empty rectangles draw nothing and still retain their normal command charge.

Browser nearest images containing one texel use pixel-center coverage with the lower-neighbor boundary tie rule. Thin pixel strips retain their source color.

Game rectangle/circle colors and sprite pixels use straight RGBA bytes. Native game drawing premultiplies encoded RGB bytes for source-over compositing, with a conversion separate from the app's UI styling. The conversion retains supplied opaque-color bytes. Maintainers can run `tests/blending_gui.py` to compare rectangles, nearest sprites and ordered overlaps with SDL in native and browser players.

These functions preserve the source checks, signatures, isolated compiler and Wasm restrictions. Games cannot replace the injected implementation or declare their own host imports.

## Recorded effects on desktop

`examples/good/recorded-effects` plays a generated chime when Start/Enter is
pressed. It uses no guest dependencies. Select this mode with `audio = true`
under `[permissions]` and `effects_memory_bytes = 1048576` under `[limits]`.
The effects share is 64 KiB to 4 MiB and comes out of the existing hard memory
limit and the player's memory ceiling. For example, reserving 1 MiB under a
16 MiB effective hard limit leaves 15 MiB for game memory. Include room for
cache metadata, output conversion and temporary loading as well as recordings.

- `gamepkg::effect_play("sounds/bounce.wav")` stages a recorded sound.
- `gamepkg::effect_volume(64)` sets effect gain from 0 to 128.
- `gamepkg::effect_pause(true)` freezes voice positions; `false` resumes them.
- `gamepkg::effect_stop()` stops all current effect voices.

Assets must be canonical little-endian 44.1 kHz stereo S16 WAV, with a standard
44-byte header, at most 2 MiB of PCM per recording. Stored package entries and
resolved shared assets are supported. Compressed entries fail explicitly until
their decompressor workspace is included in the shared accounting. The host
checks verified scoped paths and the complete entry CRC before caching PCM.

The host uses four first-free voices, mixes with sequential integer saturation,
and converts the combined stream once to its 48 kHz output. Voices advance on
the audio device clock independently of game ticks. A fifth simultaneous voice
is rejected and reported by the output backend. Muting gain still advances
voices. Cache metadata is fixed at 32 recordings, and a tick can stage at most
32 controls. Full caches reject new names without evicting active recordings.

Calls return whether their arguments and staged request were accepted; final
device queue or voice exhaustion can still fail later. A failed tick, save or
history write discards its staged commands. A rejected output batch is discarded
as a whole. The mode rejects `audio_submit`/`audio_submit_stereo` to avoid mixing
two incompatible playback paths. Omitting the effects share keeps the existing
PCM API and disables these recorded-effect calls. Headless embedding must attach
a trusted output publisher; desktop playback does this automatically.

Source-built hosts support desktop native/core/component playback and core/component browser exports when the audio companions are embedded. Browser controls are prepared before the save/history checkpoint and applied only after success. Failed checkpoints discard new cache entries and commands without replay. Players need no Python, external decoder, additional game crates, microphone access or file paths.

## Recorded music

Declare `audio = true` and `music_memory_bytes = 7340032` (7 MiB) to use the
bundled host MP3 decoder. The share comes out of the signed hard limit and the
player's memory ceiling. With a 16 MiB effective hard limit, 7 MiB for music and
1 MiB for effects leaves 8 MiB for the game. Include the decoder's declared
memory, host staging and output converter in the music share. Insufficient
memory fails explicitly; the host does not increase the game's limit.

- `gamepkg::music_play("music/theme.mp3")` requests a verified asset.
- `gamepkg::music_volume(64)` sets integer gain from 0 to 128.
- `gamepkg::music_pause(true)` pauses; `false` resumes.
- `gamepkg::music_stop()` stops the current track.
- `gamepkg::music_finished()` reports natural track completion.
- `gamepkg::music_failed()` reports asynchronous loading or decoding failure.

Control calls report staging acceptance. The track loads asynchronously after
execution, save and history success; poll completion/failure on later ticks.
Failed ticks discard controls and preserve prior music. Invalid complete music
batches reject their staged effects too; denied effect output also prevents the
music batch from publishing. Decoder faults after acceptance remain asynchronous
failures and can be followed by a new Play request. At most 32 music operations
are staged per tick. Only the final same-tick track replacement loads.

Music accepts stored package MP3 assets and uses verified scoped readers. ZIP
compressed music entries fail explicitly until decompressor workspace is
accounted. Music advances on the output clock independently of game ticks, mixes
at 44.1 kHz before the shared 48 kHz conversion, and can coexist with recorded
effects. Declaring either recorded-audio share disables premixed PCM submission.
No guest dependency, decoder file, Python installation or player file path is
required. Source-built hosts support desktop native/core/component and core/component browser exports with embedded companions. Browser music loads asynchronously after a successful checkpoint; Stop/replacement cancels older startup. Declared shares include decoder, cache, transfer and converter reservations and reduce the guest memory ceiling. Browser compiler/JIT/GC and caller-owned asset storage are separate from those explicit reservations.

Browser decoder input uses sequential transfers of at most 64 KiB. The complete
upload has a fixed five-second allowance; each acknowledgement is limited to
100 ms. Codec open, read and rewind each retain their 100 ms execution limit.
This separates message scheduling for large assets from codec execution without
renewing the aggregate upload allowance or increasing audio memory reservations.

## Slang shaders, textures and audio

Use the injected shader and audio APIs directly. `examples/good/media-game` demonstrates them without dependencies. Declare each Slang source, entry and stage in `[[shaders]]`. The host verifies the signed source, compiles it in isolation on Build/Rebuild, validates resource reflection, caches the result, and selects the configured playback backend. Games never run a compiler themselves or supply precompiled shader binaries.

```rust
if let Some(shader) = gamepkg::Shader::from_slang("shaders/texture.slang", "blueMain") {
    shader.draw_texture("texture.png");
}
gamepkg::audio_submit(&[100, -100]);
```

`Shader::from_slang(source, entry)` resolves only signed fragment entries; unknown source/entry pairs return `None`. `draw()` draws a resource-free pass; `draw_rgba(width, height, pixels)` supplies a private RGBA snapshot; `draw_texture(path)` loads and decodes a PNG from the package's virtual `assets/` folder. Paths never grant host filesystem access. PNG inputs are capped at 2 MiB, decoded images at 512×512 pixels, decoder allocations at 8 MiB, and queued image data at 8 MiB per frame by default (32 MiB with `large-images-v1`). The host owns the sampler and texture. Extra shader resources, includes and module imports are rejected. Raw GPU handles are never exposed.

For texture sampling, use the Slang declaration and separate-sampler branch in `examples/good/media-game/shaders/texture.slang`. GLSL plays directly; supported SPIR-V/WGSL passes translate to the host renderer. Desktop playback supports fragment passes, not arbitrary compute dispatch. Wasm deadlines do not interrupt GPU work; compiler restrictions and bounded renderer resources are separate protections.

Set `[permissions] audio = true` for output. `gamepkg::audio_submit(samples)` accepts mono signed 16-bit samples at 48,000 Hz; `gamepkg::audio_submit_pcm16_le(bytes)` decodes explicit little-endian PCM. `gamepkg::audio_submit_stereo(samples)` accepts interleaved left/right signed 16-bit values at the same rate; its length must be even. The runtime caps the total at 1,600 sample values per tick (800 stereo frames), including multiple submissions. A tick may submit mono or stereo, but cannot mix nonempty formats; an empty submission does not select a format. Odd byte counts, oversized buffers and denied permissions return `false`. Audio is discarded if the tick traps. The host handles the output device, volume and resampling; games receive no microphone or device access. These are PCM APIs, not compressed-audio or WAV container decoders.

## Larger original artwork

Ordinary source games can select a fixed rendering preset in the signed manifest:

```toml
[limits]
render_profile = "large-images-v1"
recommended_memory_bytes = 268435456
hard_memory_bytes = 268435456
```

This preset allows 32 MiB of image data per frame, a 128 MiB immutable decoded-image cache with at most 256 paths in native and Wasm desktop sessions, and a 128 MiB browser decoded-image cache. Web exports allow 128 MiB of encoded assets and precise-image fallback data together; an individual encoded asset remains capped at 64 MiB. These host artwork buffers are additional to guest memory and graphics-driver storage. The game page shows the extra artwork allowance. The signed hard memory and any recommended memory must be at least 256 MiB, and a lower player memory ceiling prevents launch. This preset is for ordinary source games; reviewed built-in engines cannot request it.

Omitting `render_profile` preserves the existing 8 MiB frame allowance, 1 MiB/32-path desktop decoded cache, 32 MiB browser decoded cache and 32 MiB web export allowance. Unknown profile names are rejected. Both presets retain the 512×512 per-image dimensions, 2 MiB encoded PNG bound, 1,024 draw commands, tick deadlines and full per-draw charges, including repeated cached draws, straight-alpha sprites and shader textures. Clearing the frame does not refund image charges; the next tick resets them. Large originals must be tiled within these per-image bounds. Use overlapping edge texels and clipping when linear filtering must reproduce the untiled image.

## Execution limits

There is no instruction metering or instruction-budget setting. The runtime interrupts Wasm ticks and start functions using host time deadlines, enforces the lower of the signed memory cap and player ceiling, and bounds draw commands, images, audio and saves. A stopped tick discards pending drawing/audio/save changes. Old instruction-budget fields are accepted only for reading existing packages/settings; they are ignored and omitted when writing new data.

### Migrate a dependency-based package

Remove all Cargo dependencies and reduce the lockfile to the root package. Replace former wrapper calls with `gamepkg::` functions. Use qualified Rust conversions such as `u32::from_be_bytes` and `u32::to_le_bytes` for explicit-endian values. Recalculate the lockfile hash, increase the game version, and sign with the same creator key. Older dependency-bearing packages are rejected; legacy local approvals cannot exempt them.

## Controller and touch input

Games consume one `u32` input value per tick. The same buttons work with the keyboard, a controller, or the player's touch regions. Set `[permissions] input = true`; otherwise the runtime passes zero.

```rust
pub fn game_tick(input: u32, state: u64) -> u64 {
    let mut next = state;
    if gamepkg::held(input, gamepkg::RIGHT) {
        next = next.wrapping_add(1);
    }
    if gamepkg::pressed(input, gamepkg::B) {
        next = 0;
    }
    next
}
```

`pressed` detects newly pressed buttons; `held` detects continuing presses. Constants are `LEFT`, `RIGHT`, `UP`, `DOWN`, `A`, `B`, `X`, `Y`, `L`, `R`, `START`, and `SELECT`. These are digital controls; this API does not expose raw touch coordinates, pressure, controller identities, or analog values to games.

The raw mask constants `BUTTON_A/B/X/Y/L/R/START/SELECT` and the corresponding
`HELD_*` constants, including `HELD_LEFT/RIGHT/UP/DOWN`, are also shared by native,
core and component source builds. Use the named constants instead of hard-coded
bit positions. Older hosts may need rebuilding for the complete component set.

Keyboard press bits ignore OS key repeat. If two keyboard bindings share an
action (such as Left and A), it stays held until both are released and pressing
the second binding does not create another edge. A quick press/release within
one frame still supplies a press bit. Browser exports use the same behavior and
held-bit layout as the desktop app; losing focus clears pending keyboard input.

The desktop host uses pinned `gilrs 0.10.10` for Linux/Windows controller input and the existing `egui 0.31.1` input layer for touch. These are host dependencies, not allowed guest dependencies: games cannot open devices or windows. D-pad and the left stick map to directions with a deadzone; non-finite stick readings are ignored independently on each axis. Face buttons map by position (south=B, west=Y, east=A, north=X). Both the left bumper and lower trigger map to L; both right controls map to R. The action stays held until all corresponding controls are released. Start and Select map to their names. Multiple connected controllers contribute to the same input. The game window contains only the game. Invisible touch regions occupy the bottom third of its client area, in twelve equal columns from left to right: Left, Right, Up, Down, B, Y, A, X, L, R, Start, Select. Movement and action buttons can be held simultaneously. Losing window focus clears device input. Android controller device access and an Android GUI are not supplied by this desktop integration.

On startup or after observed focus loss, the desktop host drains pending controller
events before accepting fresh controller presses again. This work retains the
256-events-per-frame bound even for a backlog spanning multiple frames. Held
controller state can resume, but resynchronizing it does not generate a fresh
press or authorize a fresh-gesture window/file request. A new press after the
pending queue has drained works normally. Keyboard and touch use their separate
focused event paths.

## Source restrictions

Do not use aliases, renamed/wildcard imports, guest macros, closures, function pointers, dynamic dispatch, indirect calls, unsafe code, foreign declarations, binary includes, custom source paths, or direct filesystem/network/process/environment access. Do not use native-endian encoding, raw pointers, memory layout inspection, architecture-specific intrinsics or shadow primitive type names. Guest code does not receive WASI imports. All packaged Rust files are scanned, even unused files. A forbidden-construct error names the offending source file. Avoid using a function name for a local variable: function-item values are rejected by the same checks that prevent indirect calls.

Source checks make code easier to inspect; isolated compilation and bounded Wasm execution enforce additional boundaries. A signature proves the contents came from a key, not that the code is harmless.

## Build and test

Install the host and compiler tools using the repository installation guide. Keep the signing key and output package outside the source folder.

```sh
gamepkg keygen -o /path/to/private/creator.key
gamepkg pack /path/to/game -o /path/to/output/game.gamepkg --key /path/to/private/creator.key
gamepkg verify /path/to/output/game.gamepkg
gamepkg install /path/to/output/game.gamepkg --trust-creator
gamepkg build com.example.game
gamepkg run com.example.game
gamepkg-gui
```

Replace the ID with your manifest ID. For the input example use `com.gamepkg.input`. The desktop player supplies controller and touch controls; the CLI is useful for deterministic frame checks. Linux source builds use bubblewrap; ordinary Windows Rust source builds use verified native tools in AppContainer/jobs. The optional Windows Wasm build uses its configured Linux compiler connection. Optimization settings change local builds without expanding game permissions.

## Native builds, Vulkan and networking

The default Build for ordinary Rust games on Linux/Windows compiles directly for the local CPU and runs in GamePKG's isolated native service process. Build Wasm is an explicit alternative. The same source and no-dependency rules apply to both. Direct standard I/O and thread APIs are also rejected; use the host functions. Vulkan is the default desktop renderer, with WGSL or SPIR-V output compiled from Slang. Guests receive no raw window, Vulkan or socket handles.

See [native runtime and build rules](https://github.com/centrexity/GamePKG/blob/main/docs/NATIVE_RUNTIME.md) and [network permissions and API](https://github.com/centrexity/GamePKG/blob/main/docs/NETWORKING.md). HTTPS GET, TCP and UDP use asynchronous host calls controlled by the signed `network = true`/`false` permission. Enabled games can use internet and local-network addresses without endpoint lists. Legacy `network = "none"` remains disabled; earlier enabled transport names now enable all supported networking.

## Describing a game

GamePKG 0.1.13 adds optional signed display metadata at the top level of `manifest.toml`, before any `[limits]` or other table:

```toml
title = "Puzzle Garden"
description = "A relaxed puzzle adventure. Match tiles to explore the garden."
author = "Example Studio"
homepage = "https://example.com/puzzle-garden"
genres = ["Puzzle", "Adventure"]
engine_version = ">=0.1.13, <0.2.0"
```

Title (256 bytes), description (4096 bytes, including optional newlines), author (128 bytes), homepage (2048 bytes), and up to eight genres (32 bytes each) are optional. Text is rendered literally, without HTML or Markdown. Control sequences and bidirectional formatting controls are rejected; descriptions can contain line breaks. Homepages use the same HTTPS/Tor URL rules as package links. Genre labels must be unique, ignoring case. Author is a self-reported display name; creator identity remains the signing key.

Existing packages need none of these fields and keep their IDs as fallback titles. Metadata changes require a newly signed package and a higher game version. GamePKG 0.1.13 still reads older packages; update older hosts before importing packages or lists that use the new fields.

The guest ABI version is independent of the host product version. Host-only
features may advance the product version without invalidating signed games: the
current guest ABI remains `0.1.38`, so requirements such as `^0.1.0` and
`>=0.1.13, <0.2.0` continue to match.

A `.gamepkglist` entry can also include `description = "..."` with the same text limits. Catalog titles and descriptions are unverified preview text; after installation the signed manifest supplies the displayed information. Importing descriptions downloads no games.

## Reviewed folder-backed engines

Only exact host-approved built-in engine profiles may request a `[game_data]` folder. The user selects the original installation through the system folder picker. The host remembers it for the signed game and creator, pins directory handles at launch and mounts only the declared data directories read-only. These packages must use their reviewed launcher template; extra Rust modules, C/C++ source, build scripts and dependencies are rejected. See the engine's repository documentation for its profile, source provenance, required tools and resource limits. Ordinary guest memory and image limits remain unchanged.

A host-approved native selector can sign `game_data.user_selected_servers = true` to expose remembered join, hosting and master launch preferences in the library or `configure-network`. These preferences do not restrict an enabled network permission. Blank fields clear launch commands; `network = false` disables access regardless of those fields. Local/private addresses need no separate opt-in. Ordinary guest source cannot change these host-only launch preferences.

## Player-selected import and export

Declare each file purpose in the signed manifest. This is optional and default
denied. It also requires `permissions.input = true`:

```toml
[[permissions.files]]
id = "patterns"
title = "Level pattern text"
extensions = ["txt"]
max_bytes = 1048576
read = true
write = true
```

Call `gamepkg::file_import(0)` or `file_export(0, "pattern.txt", bytes)` during a
tick that receives a fresh focused keypress or pointer-button press. The index
addresses the signed list above. Each action permits at most one request; held
key repeats and later ticks do not preserve that authorization. Requests become
visible to the host only after the tick succeeds. The desktop app opens its
system Open/Save dialog asynchronously. Browser exports show explicit upload or
save/download controls, requiring another player action. The CLI does not open
dialogs. Games never receive host paths, directory access or reusable OS handles.
This API needs the updated source host; older release binaries may not expose it.

The request returns `Some(handle)` or `None` for unavailable, denied or invalid
requests. Poll `file_status(handle)` each tick:

| Status | Meaning |
| --- | --- |
| 1 | Waiting for the player or host |
| 2 | Imported file ready; `size` and `name_bytes` are available |
| 3 | Export completed or handed to the browser download manager |
| 4 | Player cancelled |
| 5 | Request failed |

`file_name(handle, output)` copies only the selected basename as UTF-8.
`file_read(handle, offset, output)` reads at most 64 KiB from the selected
read-only snapshot. Loop over chunks for larger inputs. Reads do not consume
file bytes. `file_close(handle)` releases a completed request; pending requests
cannot be closed and replaced to flood the player with dialogs. A request and
its result belong to one running game instance. Stale replies cannot be applied
to a replacement game. Cancellation and errors must preserve the working game data.

There are at most 32 purposes, each with a unique ASCII ID, a short title and
1–8 lowercase alphanumeric extensions. Imports are capped at 64 MiB, or the
smaller declared limit. Export-enabled purposes are capped at 1 MiB, including
both directions when `read` and `write` share a purpose. Only one request/result
is retained at a time. Names must be portable basenames, without traversal,
streams, control characters or Windows device names. Native selection rejects
symlinks and non-regular files; exports atomically replace only the explicitly
chosen destination. The filename supplied by the guest is a suggestion, never
an automatic output path. No microphone, device, process or network access is
added. The guest is responsible for validating its actual file format.

These operations do not yet provide a directory/resource browser, remembered
mod folders, streaming media resources or large recording exports. Those remain
separate requirements for the engine ports.


Browser export may store larger canonical effect WAVs losslessly compressed.
Game source continues to read the original WAV bytes and call the same effect
functions. The exported player uses bounded reusable decoding buffers, reserved
inside the existing hard memory allowance; the exported guest memory maximum
is reduced to leave room for both owners. The exporter keeps raw storage when
compression would not save space or would leave too little guest memory. The
32 MiB encoded asset limit, effect cache limits and execution deadlines still
apply. Players need no external decoder, Python or other preparation tools.


## Native launch options

See [Launch options](LAUNCH_OPTIONS.md) for signed renderer defaults, supported choices and per-game player overrides.

## Fidelity helpers in the native SDK

The GamePKG-owned client adds deterministic helpers for fixed-width vectors,
J3D/GX v1 and v2 state identity, profile, material slots, framebuffers and host
rasterization, VI/DAC presentation events and real-timing logical callbacks,
bounded THP read-ahead, guest-supplied font atlases with kerning, exact-frame
rumble cancellation, and JAudio-style voice, bus, automation and event controls.
The vector helpers are selected entirely at compile time inside the generated
Rust/C source: SSE2 or AVX2 on x86 and NEON on AArch64, with a fixed scalar
fallback elsewhere. Optimized native builds may use `target-cpu=native`, but no
CPUID query, runtime dispatch table, intrinsic token or target-architecture query
is visible to guest source. All other fidelity helpers are fixed-wire service
calls. No game dependency, pointer, shader source, native handle or callback
pointer is exposed; callbacks are host-invoked logical IDs only. See
`docs/PORT_SERVICES.md` for exact operations, units, error codes and limits.
