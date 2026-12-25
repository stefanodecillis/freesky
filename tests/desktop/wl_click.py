#!/usr/bin/env python3
"""Minimal Wayland zwlr_virtual_pointer_v1 client for headless Sway click-through tests."""

import argparse
import os
import socket
import struct
import sys
import time


def pad4(n: int) -> int:
    return (n + 3) & ~3


def pack_string(s: str) -> bytes:
    raw = s.encode("utf-8") + b"\x00"
    return struct.pack("<I", len(raw)) + raw + b"\x00" * (pad4(len(raw)) - len(raw))


def send_msg(sock: socket.socket, obj_id: int, opcode: int, payload: bytes = b"") -> None:
    size = 8 + len(payload)
    sock.sendall(struct.pack("<II", obj_id, (size << 16) | opcode) + payload)


def recv_exact(sock: socket.socket, n: int) -> bytes:
    buf = bytearray()
    while len(buf) < n:
        chunk = sock.recv(n - len(buf))
        if not chunk:
            raise EOFError("Wayland socket closed")
        buf.extend(chunk)
    return bytes(buf)


def read_events_until_callback(sock: socket.socket, cb_id: int, on_event) -> None:
    while True:
        hdr = recv_exact(sock, 8)
        obj_id, size_op = struct.unpack("<II", hdr)
        size = size_op >> 16
        opcode = size_op & 0xFFFF
        payload = recv_exact(sock, size - 8) if size > 8 else b""
        on_event(obj_id, opcode, payload)
        if obj_id == cb_id and opcode == 0:
            return


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("x", type=int)
    parser.add_argument("y", type=int)
    parser.add_argument("--width", type=int, default=1280)
    parser.add_argument("--height", type=int, default=800)
    parser.add_argument("--hover-ms", type=int, default=80)
    parser.add_argument("--hold-ms", type=int, default=50)
    args = parser.parse_args()

    runtime_dir = os.environ["XDG_RUNTIME_DIR"]
    display = os.environ["WAYLAND_DISPLAY"]
    path = display if os.path.isabs(display) else os.path.join(runtime_dir, display)

    sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    sock.connect(path)

    registry_id = 2
    sync1_id = 3
    vpm_id = 4
    vp_id = 5
    sync2_id = 6
    sync3_id = 7

    vpm_global = None

    def on_event(obj_id: int, opcode: int, payload: bytes) -> None:
        nonlocal vpm_global
        if obj_id == registry_id and opcode == 0:
            name, str_len = struct.unpack_from("<II", payload, 0)
            iface = payload[8 : 8 + str_len - 1].decode("utf-8", errors="replace")
            ver_off = 8 + pad4(str_len)
            version = struct.unpack_from("<I", payload, ver_off)[0]
            if iface == "zwlr_virtual_pointer_manager_v1":
                vpm_global = (name, version)

    send_msg(sock, 1, 1, struct.pack("<I", registry_id))  # wl_display.get_registry
    send_msg(sock, 1, 0, struct.pack("<I", sync1_id))  # wl_display.sync
    read_events_until_callback(sock, sync1_id, on_event)

    if vpm_global is None:
        print("zwlr_virtual_pointer_manager_v1 not advertised by compositor", file=sys.stderr)
        return 1

    name, version = vpm_global
    bind_payload = struct.pack("<I", name) + pack_string("zwlr_virtual_pointer_manager_v1") + struct.pack("<II", min(version, 1), vpm_id)
    send_msg(sock, registry_id, 0, bind_payload)  # wl_registry.bind
    send_msg(sock, vpm_id, 0, struct.pack("<II", 0, vp_id))  # create_virtual_pointer(seat=null, id=vp_id)
    send_msg(sock, 1, 0, struct.pack("<I", sync2_id))
    read_events_until_callback(sock, sync2_id, on_event)

    # Give GTK clients a brief moment to bind the newly advertised wl_pointer capability.
    time.sleep(0.08)

    now_ms = int(time.monotonic() * 1000) & 0xFFFFFFFF
    send_msg(sock, vp_id, 1, struct.pack("<IIIII", now_ms, args.x, args.y, args.width, args.height))  # motion_absolute
    send_msg(sock, vp_id, 4)  # frame
    time.sleep(args.hover_ms / 1000.0)

    now_ms = int(time.monotonic() * 1000) & 0xFFFFFFFF
    send_msg(sock, vp_id, 2, struct.pack("<III", now_ms, 272, 1))  # BTN_LEFT pressed
    send_msg(sock, vp_id, 4)  # frame
    time.sleep(args.hold_ms / 1000.0)

    now_ms = int(time.monotonic() * 1000) & 0xFFFFFFFF
    send_msg(sock, vp_id, 2, struct.pack("<III", now_ms, 272, 0))  # BTN_LEFT released
    send_msg(sock, vp_id, 4)  # frame

    send_msg(sock, 1, 0, struct.pack("<I", sync3_id))
    read_events_until_callback(sock, sync3_id, on_event)
    time.sleep(0.05)
    sock.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
