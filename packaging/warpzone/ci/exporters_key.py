#!/usr/bin/env python3
"""Warpzone fork: prints the exporter bundle key horizon-prepare expects for this checkout.

The same hash as `exporters::key` in crates/horizon-prepare/src/exporters.rs. The release
workflow checks the downloaded bundle against it, since CI never compiles the exporters (that
needs Minecraft's jars).
    exporters_key.py [ROOT]
"""
import hashlib
import sys
from pathlib import Path

SETTINGS = "exporters-v1 --release -proc:none -encoding UTF-8"
PARITY = "mods/horizon/src/test/java/dev/horizonlab/parity"


def key(root):
    h = hashlib.sha256(SETTINGS.encode())
    h.update((root / "crates/horizon-prepare/src/exporters.rs").read_bytes().replace(b"\r", b""))
    sources = sorted(p for p in (root / PARITY).rglob("*") if p.is_file() and p.suffix == ".java")
    sources.append(root / "research-lock.json")
    for path in sources:
        data = path.read_bytes().replace(b"\r", b"")
        h.update(f"{path.relative_to(root).as_posix()}\0{len(data)}\0".encode())
        h.update(data)
    return h.hexdigest()


if __name__ == "__main__":
    print(key(Path(sys.argv[1] if len(sys.argv) > 1 else ".").resolve()))
