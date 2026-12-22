"""game_main relative clock and deadline regressions. Historical tick fixture retained in private evidence."""
from pathlib import Path
import subprocess

if __name__ == "__main__":
    subprocess.run(["cargo", "test", "--locked", "--all-features", *['--test', 'frame_clock']],
                   cwd=Path(__file__).resolve().parents[1], check=True)
