#!/usr/bin/env python3
"""Regenerate crates/polychrome/src/devices/openrgb_detectors.tsv.

Lists every USB HID detector in an OpenRGB source tree for the vendors
Polychrome also drives itself (Razer, ASUS Aura, NZXT, Gravastar), as
"detector name <TAB> vid <TAB> pid". Polychrome turns off a detector in
its bundled OpenRGB only when it drives every id the detector covers, and
leaves the rest to OpenRGB.

Usage: gen.py <OpenRGB source dir> > crates/polychrome/src/devices/openrgb_detectors.tsv
(use the source of the exact OpenRGB release package.ps1 downloads).
"""

import os
import re
import sys

VENDORS = {0x1532, 0x0B05, 0x1E71, 0x3554}


def strip_comments(t):
    t = re.sub(r"/\*.*?\*/", "", t, flags=re.S)
    return re.sub(r"//[^\n]*", "", t)


def main(root):
    texts = {}
    for dp, _, fns in os.walk(root):
        if "/.git" in dp:
            continue
        for f in fns:
            if f.endswith((".h", ".cpp", ".hpp")):
                p = os.path.join(dp, f)
                texts[p] = strip_comments(open(p, errors="ignore").read())

    defines = {}
    for t in texts.values():
        for m in re.finditer(r"^\s*#define\s+(\w+)\s+(\(?\s*0x[0-9A-Fa-f]+\s*\)?|\w+)\s*$", t, re.M):
            defines.setdefault(m.group(1), m.group(2).strip("() "))

    def value(tok, depth=0):
        tok = tok.strip().strip("()").strip()
        if re.fullmatch(r"0x[0-9A-Fa-f]+", tok):
            return int(tok, 16)
        if re.fullmatch(r"\d+", tok):
            return int(tok)
        if tok in defines and depth < 6:
            return value(defines[tok], depth + 1)
        return None

    rows = set()
    controllers = os.path.join(root, "Controllers")
    for path, t in texts.items():
        if not path.startswith(controllers):
            continue
        for m in re.finditer(r"\b(REGISTER_\w*HID\w*DETECTOR\w*)\s*\(([^;]*?)\)\s*;", t, re.S):
            name = re.match(r'\s*"([^"]*)"', m.group(2))
            args = [a.strip() for a in m.group(2).split(",")]
            if not name or len(args) < 4:
                continue
            vid, pid = value(args[2]), value(args[3])
            if vid in VENDORS and pid is not None:
                rows.add((name.group(1), vid, pid))

    for name, vid, pid in sorted(rows):
        print(f"{name}\t{vid:04X}\t{pid:04X}")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
