"""Recorded audio permission, bounded cache and service regressions. Historical tick fixture retained in private evidence."""
from pathlib import Path
import subprocess

if __name__ == "__main__":
    subprocess.run(["cargo", "test", "--locked", "--all-features", *['--test', 'audio_effect_assets', '--test', 'effects_manifest', '--test', 'audio']],
                   cwd=Path(__file__).resolve().parents[1], check=True)
