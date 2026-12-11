# GamePKG Flatpak

`build.sh` turns a `gamepkg-<version>-linux-x86_64.tar.gz` release archive into
an installable `gamepkg-<version>-x86_64.flatpak` bundle:

```sh
packaging/flatpak/build.sh dist/gamepkg-0.3.1-linux-x86_64.tar.gz
```

The result and its `.sha256` are written to `~/gamepkg-flatpak` by default;
pass `--output-dir DIR` to place them elsewhere. Building needs
`org.freedesktop.Platform` and `org.freedesktop.Sdk` 25.08 installed for the
current user.

## Why the bundle delegates to the host

GamePKG is a host package manager. It verifies signed source packages, builds
them with the user's installed Rust toolchain and runs each game inside its own
bubblewrap sandbox, systemd scope and cgroup limit. Flatpak blocks user and
mount namespace creation inside its sandbox, with or without `--allow=devel`,
so a nested GamePKG build sandbox cannot work there.

The Flatpak therefore ships a small `gamepkg-flatpak` launcher. The launcher
reads `app-path` from `/.flatpak-info` and starts the released `gamepkg-gui`
(or `gamepkg` for the CLI) on the host through `org.freedesktop.Flatpak`. The
launcher sets `GAMEPKG_FLATPAK=1`, so portable in-app updates stay disabled and
Flatpak remains the update source. Host requirements are the same as for the
portable release: `bubblewrap`, `prlimit`, `timeout`, a user systemd session, a
Rust toolchain with `wasm32-unknown-unknown`, and Slang.

Install a local bundle with:

```sh
flatpak install --user ./gamepkg-0.3.1-x86_64.flatpak
```

The CLI is reachable through the launcher:

```sh
flatpak run --command=gamepkg-flatpak-cli com.gamepkg.GamePKG --version
```

## Files

- `com.gamepkg.GamePKG.yml` — canonical manifest for the 0.3.1 release. Update
  the archive URL, version and SHA-256 for each release.
- `gamepkg-flatpak.c` — host-forwarding launcher compiled into the bundle.
- `com.gamepkg.GamePKG.desktop`, `com.gamepkg.GamePKG.metainfo.xml`,
  `icons/` — desktop integration.
- `build.sh` — offline bundle builder used for the release asset.

`build.sh` builds the bundle directly with `flatpak build-init`, `build-finish`,
`build-export` and `build-bundle`, so it does not need `flatpak-builder`. The
manifest is provided for software centers and for rebuilding with
`flatpak-builder` when the archive is reachable.

A local bundle is not GPG-signed. Verify its `.sha256` before installing, and
use a signed repository or a Flathub-hosted build for unattended deployment.
