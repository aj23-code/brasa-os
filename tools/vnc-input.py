#!/usr/bin/env python3
"""Click and type in the test VM over its VNC port (no password, localhost).

QEMU's monitor can't click, so this speaks just enough of the RFB protocol
(VNC) to send pointer and key events, as a VNC viewer would.

Usage: tools/vnc-input.py ACTION...
  click X Y          left click at X,Y (screen pixels)
  rclick X Y         right click at X,Y
  move X Y           move the pointer
  drag X1 Y1 X2 Y2   press at X1,Y1, move to X2,Y2, let go
  scroll X Y N       turn the wheel at X,Y: N notches down (negative: up)
  type TEXT          type text (ASCII)
  key NAME           press a key: Return, Escape, Tab, BackSpace, Up, Down, ...
                     or a combination: Super+Return, Control+c
  sleep SEC          wait
  resize W H         ask for a screen size (VNC SetDesktopSize); QEMU also turns
                     on a virtual GPU's extra output this way (BRASA_VM_SCREENS=2)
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
    "Shift": 0xFFE1, "Control": 0xFFE3, "Alt": 0xFFE9, "Super": 0xFFEB, "Delete": 0xFFFF, "Print": 0xFF61,
    **{f"F{n}": 0xFFBE + n - 1 for n in range(1, 13)},
}


def connect(port, resize=False):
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
    # SetEncodings: raw, QEMU's pointer-type-change so it knows the pointer
    # is absolute, and (only when resizing: it makes QEMU drop the next key
    # release) extended desktop size, so it accepts resize requests.
    encodings = [0, -257] + ([-308] if resize else [])
    s.sendall(struct.pack(">BxH", 2, len(encodings)) + struct.pack(f">{len(encodings)}i", *encodings))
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
    s, _, _ = connect(int(os.environ.get("BRASA_VNC_PORT", "5900")), resize="resize" in args)
    x = y = 0
    i = 0
    while i < len(args):
        a = args[i]
        if a in ("click", "rclick", "move"):
            x, y = int(args[i + 1]), int(args[i + 2])
            pointer(s, x, y, 0)
            time.sleep(0.1)
            if a in ("click", "rclick"):
                pointer(s, x, y, 1 if a == "click" else 4)
                time.sleep(0.08)
                pointer(s, x, y, 0)
            i += 3
        elif a == "drag":
            # Press at X1,Y1, move to X2,Y2 in steps, let go.
            x1, y1, x2, y2 = (int(v) for v in args[i + 1 : i + 5])
            pointer(s, x1, y1, 0)
            time.sleep(0.05)
            pointer(s, x1, y1, 1)
            # QEMU hands a press over with the next position it sees: wait, so
            # the press lands where it was made.
            time.sleep(0.15)
            for step in range(1, 11):
                pointer(s, x1 + (x2 - x1) * step // 10, y1 + (y2 - y1) * step // 10, 1)
                time.sleep(0.03)
            pointer(s, x2, y2, 0)
            x, y = x2, y2
            i += 5
        elif a == "scroll":
            x, y, n = int(args[i + 1]), int(args[i + 2]), int(args[i + 3])
            pointer(s, x, y, 0)
            # Wheel notches are presses of button 4 (up) or 5 (down).
            button = 16 if n > 0 else 8
            for _ in range(abs(n)):
                pointer(s, x, y, button)
                pointer(s, x, y, 0)
                time.sleep(0.03)
            i += 4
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
        elif a == "resize":
            w, h = int(args[i + 1]), int(args[i + 2])
            s.sendall(struct.pack(">BxHHBx", 251, w, h, 1) + struct.pack(">IHHHHI", 0, 0, 0, w, h, 0))
            i += 3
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
