"""Host music control, transaction and decoder regressions. Historical tick fixture retained in private evidence."""
from pathlib import Path
import subprocess

if __name__ == "__main__":
    subprocess.run(["cargo", "test", "--locked", "--all-features", *['--lib', 'music::tests']],
                   cwd=Path(__file__).resolve().parents[1], check=True)
