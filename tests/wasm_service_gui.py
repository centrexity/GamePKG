"""Exercise signed ordinary and optimized game_main Wasm builds in the actual player."""
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import time

from PIL import Image
from Xlib import display, protocol
from gui_test_support import start_display, stop_process


PROJECT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("GAMEPKG_TEST_BINARY_DIR", PROJECT / "target/release"))
GAME = "com.gamepkg.wasm-service-demo"


def main():
    with tempfile.TemporaryDirectory(prefix="gamepkg-service-wasm-gui-") as directory:
        root = Path(directory)
        library = root / "library"
        config = root / "settings.toml"
        config.write_text('automatic_update_checks=false\ncheck_app_updates_on_startup=false\nmute_audio=true\n')
        env = dict(os.environ, GAMEPKG_HOME=str(library), GAMEPKG_CONFIG=str(config))
        env.pop("WAYLAND_DISPLAY", None)

        def run(*args):
            result = subprocess.run([str(BIN / "gamepkg"), *map(str, args)],
                                    env=env, capture_output=True, text=True, timeout=120)
            assert result.returncode == 0, result.stdout + result.stderr

        key = root / "key"
        package = root / "demo.gamepkg"
        run("keygen", "-o", key)
        run("pack", PROJECT / "examples/good/wasm-service-demo", "-o", package, "--key", key)
        run("install", package, "--trust-creator")
        # A real desktop is needed on drivers that cannot present through Xvfb
        # (for example a missing DRI3 extension). Never switch to CPU Vulkan.
        real_display = os.environ.get("GAMEPKG_TEST_USE_DISPLAY") == "1"
        if real_display:
            assert env.get("DISPLAY"), "GAMEPKG_TEST_USE_DISPLAY requires an existing X11 display"
        server = None if real_display else start_display(env, local_only=True)
        command = [str(BIN / "gamepkg-gui"), "--play", GAME, "--target", "wasm32"]

        def game_windows():
            found = subprocess.run(["xdotool", "search", "--onlyvisible", "--name", "Color Orbit"],
                                   env=env, capture_output=True, text=True)
            return set(found.stdout.splitlines()) if found.returncode == 0 else set()

        try:
            for optimized in (False, True):
                run("build", GAME, "--target", "wasm32", *(["--optimized"] if optimized else []))
                existing = game_windows()
                with (root / "player.log").open("w+") as log:
                    app = subprocess.Popen(command, env=env, stdout=log, stderr=log)
                    try:
                        deadline = time.monotonic() + 30
                        colors = set()
                        while time.monotonic() < deadline:
                            assert app.poll() is None, "player exited before showing a frame"
                            found = game_windows() - existing
                            if found:
                                assert len(found) == 1, "unexpected additional Color Orbit windows"
                                window = found.pop()
                                capture = root / "frame.png"
                                subprocess.run(["import", "-window", window, str(capture)], env=env, check=True)
                                with Image.open(capture) as frame:
                                    colors = {color for _, color in frame.convert("RGB").getcolors(frame.width * frame.height)}
                                if (0, 205, 190) in colors and (23, 36, 45) in colors:
                                    break
                            time.sleep(0.25)
                        else:
                            raise AssertionError(f"expected background and orbit pixels never appeared; new windows={game_windows() - existing}, sampled {len(colors)} colors: {sorted(colors)[:12]}")
                        connection = display.Display(env["DISPLAY"])
                        try:
                            target = connection.create_resource_object("window", int(window))
                            target.send_event(protocol.event.ClientMessage(
                                window=target, client_type=connection.intern_atom("WM_PROTOCOLS"),
                                data=(32, [connection.intern_atom("WM_DELETE_WINDOW"), 0, 0, 0, 0])), event_mask=0)
                            connection.flush()
                            assert app.wait(timeout=15) == 0, "window close failed"
                        finally:
                            connection.close()
                        print(f"Verified {'optimized' if optimized else 'ordinary'} WebAssembly pixels and window close")
                    except BaseException:
                        log.seek(0)
                        print(log.read())
                        raise
                    finally:
                        stop_process(app)
            artifact = library / "builds" / hashlib.sha256(package.read_bytes()).hexdigest() / "service-wasm-v1/game.wasm"
            with artifact.open("ab") as output:
                output.write(b"tamper")
            rejected = subprocess.run(command, env=env, capture_output=True, text=True, timeout=15)
            assert rejected.returncode != 0 and "Wasm module changed after build" in rejected.stderr, rejected.stderr
            print("Tampered WebAssembly rejected before player startup")
        finally:
            if server is not None:
                stop_process(server)


if __name__ == "__main__":
    main()
