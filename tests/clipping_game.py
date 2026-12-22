"""game_main compositor clip, bounds and retained-image regressions. Historical tick fixture retained in private evidence."""
from pathlib import Path
import subprocess

if __name__ == "__main__":
    subprocess.run(["cargo", "test", "--locked", "--all-features", *['--test', 'drawing', '--test', 'render_resources']],
                   cwd=Path(__file__).resolve().parents[1], check=True)
