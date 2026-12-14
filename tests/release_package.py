"""Verify the actual extracted distribution, including isolated build and desktop play."""
import argparse
import contextlib
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import time
import tomllib
from gui_test_support import start_display, stop_process
from windows_native_gui import write_recipe, matches_frame

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('archive', type=Path)
parser.add_argument('--work-dir', type=Path, help='Retain private extracted qualification files in a new directory')
args = parser.parse_args()
archive = args.archive.resolve()
expected = archive.with_suffix(archive.suffix + '.sha256').read_text().split()[0]
assert hashlib.file_digest(archive.open('rb'), 'sha256').hexdigest() == expected
if args.work_dir is not None:
    args.work_dir.mkdir(parents=True, exist_ok=False)
workspace = contextlib.nullcontext(str(args.work_dir)) if args.work_dir else tempfile.TemporaryDirectory(prefix='gamepkg-release-test-')
with workspace as directory:
    root = Path(directory)
    with tarfile.open(archive) as package:
        assert all(not member.issym() and not member.islnk() for member in package.getmembers())
        package.extractall(root / 'distribution', filter='data')
    distribution, = (root / 'distribution').iterdir()
    assert (distribution / 'examples/minimal/manifest.toml').is_file()
    assert not list((distribution / 'ports').rglob('.git'))
    build = json.loads((distribution / 'BUILD.json').read_text())
    for name, digest in build['executables_sha256'].items():
        with (distribution / 'bin' / name).open('rb') as stream:
            assert hashlib.file_digest(stream, 'sha256').hexdigest() == digest
    dependencies = json.loads((distribution / 'DEPENDENCIES.json').read_text())
    assert dependencies
    assert all((distribution / 'third-party-sources' / f"{p['name']}-{p['version']}" / 'Cargo.toml').is_file() for p in dependencies)
    assert (distribution / 'LICENSE').is_file() and (distribution / 'NOTICE').is_file()
    env = dict(os.environ, GAMEPKG_HOME=str(root / 'library'), GAMEPKG_CONFIG=str(root / 'settings.toml'), LIBGL_ALWAYS_SOFTWARE='1')
    env.pop('WAYLAND_DISPLAY', None)
    (root / 'settings.toml').write_text('automatic_update_checks = false\nmemory_ceiling_mib=2048\ntick_deadline_ms=500\nmute_audio=true\n')
    env.update(LP_NUM_THREADS='2',OMP_THREAD_LIMIT='1')
    cli = distribution / 'bin' / 'gamepkg'
    def run(*arguments):
        result = subprocess.run([str(cli), *map(str, arguments)], cwd=distribution, env=env, capture_output=True, text=True, timeout=1200)
        assert result.returncode == 0, result.stderr
        return result.stdout
    assert build['version'] in run('--version')
    gui_version = subprocess.run([str(distribution / 'bin' / 'gamepkg-gui'),'--version'],env=env,capture_output=True,text=True,timeout=10)
    assert gui_version.returncode == 0 and build['version'] in gui_version.stdout, gui_version.stderr
    assert json.loads(run('check-build-identity')) == build['app_build_identity']
    gui_identity = subprocess.run([str(distribution / 'bin' / 'gamepkg-gui'), '--check-build-identity'], env=env, capture_output=True, text=True, timeout=10)
    assert gui_identity.returncode == 0 and json.loads(gui_identity.stdout) == build['app_build_identity'], gui_identity.stderr
    assert 'web-library' not in run('--help')
    assert '--store' in run('integrity-fix','--help')
    run('keygen', '-o', root / 'creator.key')
    game_id = 'com.gamepkg.release-native-fixture'
    recipe = root / 'native-recipe'
    write_recipe(recipe, game_id)
    run('pack', recipe, '-o', root / 'game.gamepkg', '--key', root / 'creator.key')
    (root / 'creator.key').unlink()
    run('install', root / 'game.gamepkg', '--trust-creator')
    run('build', game_id, '--target', 'native')
    assert 'compiled game verified' in run('integrity-check', game_id)
    target = 'native'
    display = start_display(env)
    log_path = root / 'desktop.log'
    app = None
    try:
        with log_path.open('wb') as log:
            app = subprocess.Popen(
                [str(distribution / 'bin' / 'gamepkg-gui'), '--play', game_id, '--target', target],
                cwd=distribution, env=env, stdout=log, stderr=subprocess.STDOUT,
            )
        for _ in range(100):
            if app.poll() is not None:
                raise RuntimeError(log_path.read_text(errors='replace'))
            window = subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', r'^GamePKG native image fixture'], env=env, capture_output=True, text=True)
            if window.returncode == 0:
                title = subprocess.check_output(['xdotool', 'getwindowname', window.stdout.splitlines()[0]], env=env, text=True).strip()
                assert title == 'GamePKG native image fixture — GamePKG '+build['version'], title
                break
            time.sleep(.1)
        else:
            raise AssertionError('extracted desktop window was not found: '+log_path.read_text(errors='replace'))
        screenshot = root / 'play.png'
        from PIL import Image
        deadline=time.monotonic()+30
        while True:
            subprocess.run(['import', '-display', env['DISPLAY'], '-window', window.stdout.splitlines()[0], str(screenshot)], env=env, check=True)
            image=Image.open(screenshot).convert('RGB')
            if matches_frame(image, (0, 0, 255)):break
            assert app.poll() is None and time.monotonic()<deadline,'No expected native image in extracted player'
            time.sleep(.2)
        text = subprocess.check_output(['tesseract', str(screenshot), 'stdout'], stderr=subprocess.DEVNULL, text=True)
        assert all(label not in text for label in ['Score:','Close game','Restart','Game stopped']),text
        from Xlib import display as xdisplay,protocol
        connection=xdisplay.Display(env['DISPLAY'])
        target=connection.create_resource_object('window',int(window.stdout.splitlines()[0]))
        target.send_event(protocol.event.ClientMessage(window=target,client_type=connection.intern_atom('WM_PROTOCOLS'),data=(32,[connection.intern_atom('WM_DELETE_WINDOW'),0,0,0,0])),event_mask=0)
        connection.flush();assert app.wait(timeout=15)==0;connection.close()
    finally:
        try:
            if app is not None:
                stop_process(app)
        finally:
            stop_process(display)
print('Distribution passed: checksums, dependency sources, matching extracted CLI/GUI, audited native build, expected blue frame and clean desktop shutdown.')
