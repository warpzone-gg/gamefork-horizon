#!/usr/bin/env python3
"""Warpzone fork: copied from Warpzone (tools/macos-stubs.py), extended for Horizon.

Stub frameworks and libraries for linking the macOS launcher without the
macOS SDK (which is only licensed for Apple hardware).

Each stub is a text-based dylib (.tbd) that carries the real install name, so
the binary loads the real framework on the Mac; the symbols themselves are
bound by name at run time (`-undefined dynamic_lookup`, flat lookup). One
symbol each that the launcher really uses is exported, so the linker keeps
every load command.

    tools/macos-stubs.py <dir>   ->  <dir>/Frameworks/*.framework, <dir>/lib/*.tbd
"""
import os
import sys

TARGETS = "[ x86_64-macos, arm64-macos ]"
# name -> (install name, a symbol the launcher's dependencies use from it)
FRAMEWORKS = {
    "AppKit": ("/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit", "_NSApp"),
    "Foundation": ("/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation", "_NSLog"),
    "CoreFoundation": ("/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation", "_CFRelease"),
    "IOKit": ("/System/Library/Frameworks/IOKit.framework/Versions/A/IOKit", "_IOHIDManagerCreate"),
    "OpenGL": ("/System/Library/Frameworks/OpenGL.framework/Versions/A/OpenGL", "_CGLGetCurrentContext"),
    "ApplicationServices": ("/System/Library/Frameworks/ApplicationServices.framework/Versions/A/ApplicationServices", None),
    "CoreGraphics": ("/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics", "_CGMainDisplayID"),
    "CoreVideo": ("/System/Library/Frameworks/CoreVideo.framework/Versions/A/CoreVideo", "_CVDisplayLinkCreateWithCGDisplay"),
    "Carbon": ("/System/Library/Frameworks/Carbon.framework/Versions/A/Carbon", None),
    "Security": ("/System/Library/Frameworks/Security.framework/Versions/A/Security", "_SecRandomCopyBytes"),
    "SystemConfiguration": ("/System/Library/Frameworks/SystemConfiguration.framework/Versions/A/SystemConfiguration", None),
    # Horizon: wgpu (Metal), cpal (CoreAudio), gilrs (IOKit/GameController), winit.
    "Metal": ("/System/Library/Frameworks/Metal.framework/Versions/A/Metal", "_MTLCreateSystemDefaultDevice"),
    "QuartzCore": ("/System/Library/Frameworks/QuartzCore.framework/Versions/A/QuartzCore", "_CACurrentMediaTime"),
    "CoreAudio": ("/System/Library/Frameworks/CoreAudio.framework/Versions/A/CoreAudio", "_AudioObjectGetPropertyData"),
    "AudioToolbox": ("/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox", "_AudioComponentFindNext"),
    "AudioUnit": ("/System/Library/Frameworks/AudioUnit.framework/Versions/A/AudioUnit", None),
    "CoreMIDI": ("/System/Library/Frameworks/CoreMIDI.framework/Versions/A/CoreMIDI", None),
    "CoreServices": ("/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices", None),
    "CoreText": ("/System/Library/Frameworks/CoreText.framework/Versions/A/CoreText", None),
    "GameController": ("/System/Library/Frameworks/GameController.framework/Versions/A/GameController", None),
    "ForceFeedback": ("/System/Library/Frameworks/ForceFeedback.framework/Versions/A/ForceFeedback", None),
    "CoreHaptics": ("/System/Library/Frameworks/CoreHaptics.framework/Versions/A/CoreHaptics", None),
    "UniformTypeIdentifiers": ("/System/Library/Frameworks/UniformTypeIdentifiers.framework/Versions/A/UniformTypeIdentifiers", None),
    "WebKit": ("/System/Library/Frameworks/WebKit.framework/Versions/A/WebKit", None),
}
LIBS = {
    "objc": ("/usr/lib/libobjc.A.dylib", "_objc_msgSend"),
    "iconv": ("/usr/lib/libiconv.2.dylib", "_iconv"),
    "c++": ("/usr/lib/libc++.1.dylib", None),
}
# Headers zig's macOS libc lacks (C code that includes SDK-only headers): mimalloc's random.
HEADERS = {
    "CommonCrypto/CommonCryptoError.h": "#pragma once\ntypedef int CCCryptorStatus;\nenum { kCCSuccess = 0 };\n",
    "CommonCrypto/CommonRandom.h": "#pragma once\n#include <stddef.h>\n#include <CommonCrypto/CommonCryptoError.h>\nCCCryptorStatus CCRandomGenerateBytes(void *bytes, size_t count);\n",
}


def tbd(install, sym):
    syms = f"[ {sym} ]" if sym else "[ ]"
    out = f"--- !tapi-tbd\ntbd-version: 4\ntargets: {TARGETS}\ninstall-name: '{install}'\ncurrent-version: 1\n"
    if sym:
        out += f"exports:\n  - targets: {TARGETS}\n    symbols: {syms}\n"
    return out + "...\n"


def main():
    root = sys.argv[1]
    for name, (install, sym) in FRAMEWORKS.items():
        d = os.path.join(root, "Frameworks", f"{name}.framework")
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, f"{name}.tbd"), "w") as f:
            f.write(tbd(install, sym))
    os.makedirs(os.path.join(root, "lib"), exist_ok=True)
    for name, (install, sym) in LIBS.items():
        with open(os.path.join(root, "lib", f"lib{name}.tbd"), "w") as f:
            f.write(tbd(install, sym))
    for rel, text in HEADERS.items():
        path = os.path.join(root, "include", rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)


main()
