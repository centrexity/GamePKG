# Install GamePKG 0.4.2 on Windows

Verify `gamepkg-0.4.2-windows-x86_64.zip` against its `.sha256` file, then extract
it into a folder you control. Launch `bin\gamepkg-gui.exe`, or run
`bin\gamepkg.exe --help` in PowerShell. Keep the complete extracted folder,
including `share/gamepkg/native-service-sdk.tar.gz`. BUILD.json records the
executable hashes; dependency sources and license notices are included.

The desktop requires a working graphics driver. Vulkan is the default renderer;
`gamepkg-gui.exe --renderer opengl` explicitly selects OpenGL for the library
UI. Native raster games require Vulkan. These requirements do not establish
compatibility with every physical GPU, controller or audio device.

Choose **Add** to inspect a signed native package, review and approve its
creator and permissions, then choose **Build** and **Play**. GamePKG prepares
its verified native Rust compiler, standard library and linker. Native game
builds do not require WSL or Python. The matching source SDK is authenticated
against the app's built-in hash before the shared runtime is built. Game code
remains dependency-free and uses GamePKG-owned input, graphics, audio, file and
network services. Source/object admission, executable receipts, signed memory
limits and AppContainer/job confinement remain enforced.

**Build optimized** rebuilds the port and shared runtime with stronger
optimization and can take longer. Shader packages require the exact verified
Slang toolchain, which GamePKG can prepare on supported Windows systems.
SPIR-V/WGSL serve Vulkan; DXIL/Metal compiler availability does not establish
native playback support. Engine profiles and individual ports retain their
own migration and qualification requirements.

Version 0.4.0 retired Tick/Wasm Build, Play and web export. The old optional
WSL Wasm compiler connection and older demo recipes are not supported player
workflows in 0.4.2. Legacy signed packages remain inspectable for migration to
native `game_main` services.

Supply original ROMs or game data only when the signed package requests them.
No game media is included. Your creator approvals, library, ROM selections,
saves and settings remain in their existing locations. Keep private creator
keys private; players do not enter a signing key.

**Settings → GamePKG updates** verifies newer stable Windows releases and
installs them in versioned portable folders. Restart into the new version after
running games close. The old folder is kept for rollback. Updates use Windows
curl and require neither WSL, Python nor administrator access. Point shortcuts
to the updated executable when changing portable folders.

The x86-64 Windows artifact for this release was cross-compiled and checked
with Wine. Native Windows hardware gameplay is a separate qualification step.
See the GamePKG Ports repository for each game's prerequisites and verified
status.
