"""Successful builds export game_main; invalid entry points preserve caches."""
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
PROJECT = Path(__file__).resolve().parents[1]
CLI=Path(os.environ.get('GAMEPKG_TEST_BINARY_DIR',PROJECT/'target/release'))/'gamepkg'
with tempfile.TemporaryDirectory(prefix='gamepkg-entry-') as directory:
    root=Path(directory);source=root/'source'
    shutil.copytree(PROJECT/'examples/minimal',source)
    original=(source/'manifest.toml').read_text()
    original_source=(source/'source/src/lib.rs').read_text()
    key=root/'creator.key'
    env=dict(os.environ,GAMEPKG_HOME=str(root/'library'),GAMEPKG_CONFIG=str(root/'settings.toml'))
    def run(*args,success=True):
        if args and args[0]=='build' and '--target' not in args: args=(*args,'--target','native')
        result=subprocess.run([str(CLI),*map(str,args)],env=env,capture_output=True,text=True,timeout=900)
        assert (result.returncode==0)==success,result.stderr
        return result
    run('keygen','-o',key)
    for profile in ['game-main']:
        package_id=f'com.gamepkg.entry-{profile}'
        def publish(version,text):
            (source/'manifest.toml').write_text(original.replace('com.gamepkg.minimal',package_id).replace('version = "0.1.0"',f'version = "{version}"'))
            (source/'source/src/lib.rs').write_text(text)
            package=root/f'{profile}-{version}.gamepkg'
            run('pack',source,'-o',package,'--key',key)
            run('install',package,'--trust-creator')
            return root/'library/builds'/hashlib.sha256(package.read_bytes()).hexdigest()
        old=publish('0.1.0',original_source)
        run('build',package_id)
        assert 'compiled game verified' in run('integrity-check',package_id).stdout
        old=next(old.glob('native-v1-*/compatibility-game'))
        before=old.read_bytes()
        for version,text in [('0.2.0','pub fn tick() -> u64 { 0 }'),('0.3.0','pub fn game_tick(_: u32, _: u64) -> u64 { 0 }'),('0.4.0','pub fn game_main(_: u32) {}')]:
            output=publish(version,text)
            run('build',package_id,success=False)
            assert not list(output.glob('native-v1-*/compatibility-game')), 'invalid entry point published a build'
            assert old.read_bytes()==before, 'failed build changed the prior cache'
        module=source/'source/src/engine.rs'
        module.write_text('pub fn game_main() {}\n')
        output=publish('0.5.0','mod engine; pub use engine::game_main;')
        run('build',package_id)
        assert 'compiled game verified' in run('integrity-check',package_id).stdout
        manifest=source/'manifest.toml'
        manifest.write_text('entry_world = "unsupported-world"\n'+manifest.read_text())
        rejected=root/f'{profile}-unsupported.gamepkg'
        run('pack',source,'-o',rejected,'--key',key,success=False)
        assert not rejected.exists()
        module.unlink()
    print('Entry points passed: game_main and reexports; missing/wrong entry points and unsupported worlds rejected without cache damage.')
