"""Shared network capability and live local-peer regression. Historical tick fixture retained in private evidence."""
from pathlib import Path
import subprocess

if __name__ == "__main__":
    subprocess.run(["cargo", "test", "--locked", "--all-features", *['--lib', 'port_host::tests::enabled_multiplayer_reaches_local_peers_only_through_host_owned_handles']],
                   cwd=Path(__file__).resolve().parents[1], check=True)
