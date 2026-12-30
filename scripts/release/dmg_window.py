#!/usr/bin/env python3
"""Lays out the window that opens with the disk image: dmg_window.py VOLUME BACKGROUND

Finder keeps such things in a file .DS_Store. Having Finder write it would need somebody at a screen, so it is written
here: https://metacpan.org/dist/Mac-Finder-DSStore/view/DSStoreFormat.pod. BACKGROUND is a path inside VOLUME.
"""

import os
import plistlib
import struct
import sys

WINDOW = (600, 400)
ICONS = {"FreeSky.app": (150, 190), "Applications": (450, 190)}
# Seconds from 1904, where the time of the Macintosh begins, to 1970.
EPOCH = 2082844800


def tagged(tag, data):
    return struct.pack(">hh", tag, len(data)) + data + b"\0" * (len(data) & 1)


def alias(volume, path):
    """An alias, by which Finder finds the picture. It says nothing about the computer that has made the image."""
    name = os.path.basename(volume)
    folder, file = os.path.split(path)
    found, above, top = (os.stat(os.path.join(volume, part)) for part in (path, folder, ""))
    made, begun = int(found.st_birthtime) + EPOCH, int(top.st_birthtime) + EPOCH
    utf16 = lambda text: struct.pack(">h", len(text)) + text.encode("utf-16-be")
    body = struct.pack(
        ">h28pI2shI64pII4s4shhI2s10s",
        0, name.encode(), begun, b"H+", 0, above.st_ino, file.encode(), found.st_ino, made,
        b"\0" * 4, b"\0" * 4, -1, -1, 0, b"\0\0", b"\0" * 10,
    )
    body += tagged(0, folder.encode())
    body += tagged(16, struct.pack(">Q", begun << 16)) + tagged(17, struct.pack(">Q", made << 16))
    body += tagged(1, struct.pack(">I", above.st_ino))
    body += tagged(2, f"{name}:{folder}:\0{file}".encode())
    body += tagged(14, utf16(file)) + tagged(15, utf16(name))
    body += tagged(18, f"/{path}".encode()) + tagged(19, f"/Volumes/{name}".encode())
    body += struct.pack(">hh", -1, 0)
    return struct.pack(">4shh", b"\0" * 4, len(body) + 8, 2) + body


def record(name, code, kind, data):
    if kind == b"blob":
        data = struct.pack(">I", len(data)) + data
    return struct.pack(">I", len(name)) + name.encode("utf-16-be") + code + kind + data


def store(records):
    """The records have to be in the order of their names and codes. All of them fit into one node of the tree."""
    node = struct.pack(">II", 0, len(records)) + b"".join(records)
    head, tree, root = 5, 11, max(12, (len(node) - 1).bit_length())
    # Every block lies at a multiple of its size, the sizes being powers of two.
    places = [1 << tree | tree, 1 << head | head, 1 << root | root]
    free = [[] for _ in range(32)]
    for size in range(31):
        if size > head and size not in (tree, root):
            free[size] = [1 << size]
    table = struct.pack(">II", len(places), 0) + struct.pack(">256I", *places, *[0] * (256 - len(places)))
    table += struct.pack(">IB4sI", 1, 4, b"DSDB", 1)
    table += b"".join(struct.pack(f">I{len(at)}I", len(at), *at) for at in free)

    file = bytearray((2 << root) + 4)
    file[0:36] = struct.pack(">I4sIII16s", 1, b"Bud1", 1 << tree, 1 << tree, 1 << tree, b"\0" * 16)
    for at, data in (
        (1 << head, struct.pack(">5I", 2, 0, len(records), 1, 0x1000)), (1 << tree, table), (1 << root, node),
    ):
        file[at + 4 : at + 4 + len(data)] = data
    return bytes(file)


def main(volume, background):
    window = {
        "WindowBounds": f"{{{{200, 200}}, {{{WINDOW[0]}, {WINDOW[1]}}}}}",
        "ShowSidebar": False, "ContainerShowSidebar": False, "ShowStatusBar": False, "ShowPathbar": False,
        "ShowTabView": False, "ShowToolbar": False, "PreviewPaneVisibility": False, "SidebarWidth": 0,
    }
    icons = {
        "viewOptionsVersion": 1, "arrangeBy": "none", "iconSize": 112.0, "textSize": 13.0, "labelOnBottom": True,
        "showIconPreview": True, "showItemInfo": False, "gridSpacing": 100.0, "gridOffsetX": 0.0, "gridOffsetY": 0.0,
        "scrollPositionX": 0.0, "scrollPositionY": 0.0, "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0,
        "backgroundColorBlue": 1.0, "backgroundType": 2, "backgroundImageAlias": alias(volume, background),
    }
    plist = lambda values: plistlib.dumps(values, fmt=plistlib.FMT_BINARY)
    records = [
        record(".", b"bwsp", b"blob", plist(window)),
        record(".", b"icvl", b"type", b"icnv"),
        record(".", b"icvp", b"blob", plist(icons)),
        record(".", b"vSrn", b"long", struct.pack(">I", 1)),
    ]
    for name, (x, y) in sorted(ICONS.items()):
        records.append(record(name, b"Iloc", b"blob", struct.pack(">IIII", x, y, 0xFFFFFFFF, 0xFFFF0000)))
    with open(os.path.join(volume, ".DS_Store"), "wb") as file:
        file.write(store(records))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(os.path.realpath(sys.argv[1]), sys.argv[2])
