# Install GamePKG 0.5.1 on Linux

Verify and extract the portable archive into a folder you control:

```sh
sha256sum -c gamepkg-0.5.1-linux-x86_64.tar.gz.sha256
tar -xzf gamepkg-0.5.1-linux-x86_64.tar.gz
cd gamepkg-0.5.1-linux-x86_64
./bin/gamepkg-gui
```

Run `./bin/gamepkg --help` for the CLI. Keep
`share/gamepkg/native-service-sdk.tar.gz` beside the `bin` directory. GamePKG
verifies this source bundle against the app's built-in hash and builds its
shared runtime from locked dependencies. Players need Rust and Cargo, but no
Python or repository checkout. Game packages carry dependency-free Rust source;
GamePKG owns the input, graphics, audio, file, networking and process services.

The x86-64 archive targets Ubuntu 24.04 or a compatible system with glibc 2.39
or newer. BUILD.json records the builder's libc and executable hashes. A desktop
needs X11 or Wayland, a working Vulkan driver and audio support. OpenGL for the
library UI can be selected with `--renderer opengl`; native raster games use
Vulkan. Dependency sources and license notices accompany the distribution.

Install runtime and native build prerequisites on Ubuntu:

```sh
sudo apt install bubblewrap coreutils util-linux curl ffmpeg libasound2t64 libudev1 libvulkan1 mesa-vulkan-drivers xdg-desktop-portal xdg-desktop-portal-gtk zenity
sudo apt install build-essential pkg-config libasound2-dev libudev-dev llvm-18 clang-18 lld-18
```

Install Rust using the official instructions at https://rustup.rs. Namespace
support is required for isolated compilation. A denied sandbox stops the build;
there is no unsandboxed fallback. Shader-free native games do not need Slang.
For shader packages, use the exact Slang SDK named by GamePKG's settings and
compiler checks; the included maintainer installer can prepare it. Native
SPIR-V/WGSL rendering uses Vulkan. DXIL and Metal compilation do not establish
native playback support.

Choose **Add** to inspect a signed native package from a local file or HTTPS
URL. Review the creator fingerprint and permissions, approve installation, then
choose **Build** and **Play**. **Build optimized** rebuilds the port and shared
runtime with stronger optimization and can take longer. GamePKG retains signed
memory limits, scoped saves, publisher identity and source/object admission.

Version 0.4.0 retired the legacy Tick runtime, including its Wasm Build, Play and web export. Legacy packages remain inspectable but need migration to `game_main` services. The included source examples now build using the native service ABI.
The new optional [service-based Wasm target](WASM_SERVICES.md) is not the
legacy Tick runtime and requires explicit signed target admission.

ROMs and original game data are supplied by you and are never included in the
app. Select each required file on the game's page; locations are remembered
separately. Importing a `.gamepkglist` adds catalog entries without downloading
games or approving creators. **Refresh library** updates followed catalogs.
Use **Repair assets** or `gamepkg integrity-fix GAME_ID --store FILE` to repair
shared assets from the original store.

**Settings → GamePKG updates** can verify and install a newer stable release in
a sibling versioned folder. The previous version is retained for rollback;
your library, ROM selections, saves and settings stay in place. Updates use
curl and need neither Python nor administrator access. Keep private creator
keys private; players do not need a signing key.

Native port recipes, source provenance and individual gameplay qualification
live in the separate GamePKG Ports repository. Availability of a shared service
does not mean every port is playable.
