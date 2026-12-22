#!/usr/bin/env python3
# Warpzone fork: copied from Warpzone (tools/fat-macho.py).
"""Join thin Mach-O files or archives into one universal (fat) file, like
`lipo -create`: fat-macho.py OUT arm64=FILE x86_64=FILE. Used for the macOS
libwarpzone.a, cross-built on Linux where no lipo can read Rust's archives."""
import struct, sys
CPU = {"arm64": (0x0100000C, 0), "x86_64": (0x01000007, 3)}
ALIGN = 14  # 16 KiB, as lipo uses for arm64
out, specs = sys.argv[1], [a.split("=", 1) for a in sys.argv[2:]]
datas = [(CPU[arch], open(path, "rb").read()) for arch, path in specs]
off = 8 + 20 * len(datas)
hdr, body = struct.pack(">II", 0xCAFEBABE, len(datas)), b""
for (cpu, sub), d in datas:
    off = (off + (1 << ALIGN) - 1) & ~((1 << ALIGN) - 1)
    hdr += struct.pack(">IIIII", cpu, sub, off, len(d), ALIGN)
    body_off = off
    off += len(d)
    datas[datas.index(((cpu, sub), d))] = (body_off, d)
with open(out, "wb") as f:
    f.write(hdr)
    for body_off, d in datas:
        f.write(b"\0" * (body_off - f.tell()))
        f.write(d)
