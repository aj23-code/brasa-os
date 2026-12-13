#!/usr/bin/env python3
"""Click and type in the test VM over its VNC port (no password, localhost).

QEMU's monitor can't click, so this speaks just enough of the RFB protocol
(VNC) to send pointer and key events, as a VNC viewer would.

Usage: tools/vnc-input.py ACTION...
  click X Y          left click at X,Y (screen pixels)
  move X Y           move the pointer
  type TEXT          type text (ASCII)
  key NAME           press a key: Return, Escape, Tab, BackSpace, Up, Down, ...
                     or a combination: Super+Return, Control+c
  sleep SEC          wait
Example: tools/vnc-input.py click 20 14 sleep 1 type hello key Return
Env: BRASA_VNC_PORT (default 5900)
"""
import os
import socket
import struct
import sys
import time

KEYS = {
    "Return": 0xFF0D, "Escape": 0xFF1B, "Tab": 0xFF09, "BackSpace": 0xFF08,
    "Up": 0xFF52, "Down": 0xFF54, "Left": 0xFF51, "Right": 0xFF53,
    "Shift": 0xFFE1, "Control": 0xFFE3, "Alt": 0xFFE9, "Super": 0xFFEB, "Delete": 0xFFFF,
    **{f"F{n}": 0xFFBE + n - 1 for n in range(1, 13)},
}


def connect(port):
    s = socket.create_connection(("127.0.0.1", port), timeout=10)
    version = s.recv(12)
    if not version.startswith(b"RFB "):
        sys.exit(f"vnc-input: not a VNC server: {version!r}")
    s.sendall(b"RFB 003.008\n")
    count = s.recv(1)[0]
    if count == 0:
        sys.exit("vnc-input: server refused the connection")
    types = s.recv(count)
    if 1 not in types:
        sys.exit("vnc-input: server wants a password")
    s.sendall(b"\x01")
    if struct.unpack(">I", s.recv(4))[0] != 0:
        sys.exit("vnc-input: security handshake failed")
    s.sendall(b"\x01")  # shared: leave other viewers connected
    head = s.recv(24)
    width, height = struct.unpack(">HH", head[:4])
    name_len = struct.unpack(">I", head[20:24])[0]
    s.recv(name_len)
    # SetEncodings: raw, plus QEMU's pointer-type-change so it knows the
    # pointer is absolute.
    s.sendall(struct.pack(">BxH", 2, 2) + struct.pack(">ii", 0, -257))
    return s, width, height


def pointer(s, x, y, buttons):
    s.sendall(struct.pack(">BBHH", 5, buttons, x, y))


# QEMU turns key symbols into US keyboard keys, so shifted symbols need Shift held.
SHIFTED = set('~!@#$%^&*()_+{}|:"<>?')


def key(s, sym):
    s.sendall(struct.pack(">BBxxI", 4, 1, sym))
    time.sleep(0.03)
    s.sendall(struct.pack(">BBxxI", 4, 0, sym))
    time.sleep(0.03)


def main(args):
    s, _, _ = connect(int(os.environ.get("BRASA_VNC_PORT", "5900")))
    x = y = 0
    i = 0
    while i < len(args):
        a = args[i]
        if a in ("click", "move"):
            x, y = int(args[i + 1]), int(args[i + 2])
            pointer(s, x, y, 0)
            time.sleep(0.1)
            if a == "click":
                pointer(s, x, y, 1)
                time.sleep(0.08)
                pointer(s, x, y, 0)
            i += 3
        elif a == "type":
            for ch in args[i + 1]:
                if ch in SHIFTED or ch.isupper():
                    s.sendall(struct.pack(">BBxxI", 4, 1, KEYS["Shift"]))
                    key(s, ord(ch))
                    s.sendall(struct.pack(">BBxxI", 4, 0, KEYS["Shift"]))
                else:
                    key(s, ord(ch))
            i += 2
        elif a == "key":
            *mods, last = args[i + 1].split("+")
            for m in mods:
                s.sendall(struct.pack(">BBxxI", 4, 1, KEYS[m]))
            key(s, KEYS[last] if last in KEYS else ord(last))
            for m in reversed(mods):
                s.sendall(struct.pack(">BBxxI", 4, 0, KEYS[m]))
            i += 2
        elif a == "sleep":
            time.sleep(float(args[i + 1]))
            i += 2
        else:
            sys.exit(f"vnc-input: unknown action {a!r}\n{__doc__}")
        time.sleep(0.1)
    time.sleep(0.2)
    s.close()


if __name__ == "__main__":
    main(sys.argv[1:])
