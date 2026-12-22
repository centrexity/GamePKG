"""Linux build smoke test; needs bubblewrap, timeout, Rust, and the native compiler."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

PROJECT = Path(__file__).resolve().parents[1]
CLI = Path(os.environ.get('GAMEPKG_TEST_BINARY_DIR', PROJECT/'target/release'))/'gamepkg'
with tempfile.TemporaryDirectory(prefix='gamepkg-build-') as directory:
    root = Path(directory)
    source = root / 'source'
    shutil.copytree(PROJECT / 'examples/minimal', source)
    key = root / 'creator.key'
    key.write_text('05' * 32)
    archive = root / 'demo.gamepkg'
    library = root / 'library'
    config = root / "settings.toml"
    config.write_text("automatic_update_checks = false\n")
    env = dict(os.environ, GAMEPKG_HOME=str(library), GAMEPKG_CONFIG=str(config))
    def run(*args):
        if args and args[0]=='build' and '--target' not in args: args=(*args,'--target','native')
        p = subprocess.run([str(CLI), *map(str, args)], env=env, capture_output=True, text=True, timeout=900)
        assert p.returncode == 0, p.stderr
        return p
    run('pack', source, '-o', archive, '--key', key)
    run('install', archive, '--trust-creator')
    run('build', 'com.gamepkg.minimal')
    artifacts = list((library / 'builds').glob('*/native-v1-*/compatibility-game'))
    assert len(artifacts) == 1
    assert artifacts[0].read_bytes().startswith(b'\x7fELF')
    run('build', 'com.gamepkg.minimal')
    assert len(list((library / 'builds').glob('*/native-v1-*/compatibility-game'))) == 1
    assert 'compiled game verified' in run('integrity-check', 'com.gamepkg.minimal').stdout
    print('Isolated game_main native build and rebuild passed.')
