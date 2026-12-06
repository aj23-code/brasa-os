#!/usr/bin/env python3
"""Add or update a non-Steam shortcut in Steam's binary shortcuts.vdf (stdlib only).

Usage: steam_shortcut.py <shortcuts.vdf> --name NAME --exe EXE --start-dir DIR [--launch-options OPTS]

An existing entry with the same AppName is updated in place; otherwise one is
appended. Steam must NOT be running while the file is written (deploy.sh
handles that). A .bak copy is written next to the file before any change.
"""
import argparse
import os
import shutil
import struct
import sys
import zlib

END, MAP, STR, INT = 0x08, 0x00, 0x01, 0x02


def _cstr(data, i):
    j = data.index(b"\x00", i)
    return data[i:j].decode("utf-8", "replace"), j + 1


def parse_map(data, i):
    """Parse entries until END; returns (dict, next_index). Keys keep original order."""
    out = {}
    while True:
        t = data[i]
        i += 1
        if t == END:
            return out, i
        key, i = _cstr(data, i)
        if t == MAP:
            val, i = parse_map(data, i)
        elif t == STR:
            val, i = _cstr(data, i)
        elif t == INT:
            val = struct.unpack_from("<i", data, i)[0]
            i += 4
        else:
            raise ValueError(f"unsupported VDF type {t:#x} at offset {i - 1}")
        out[key] = val


def dump_map(m):
    buf = bytearray()
    for key, val in m.items():
        k = key.encode() + b"\x00"
        if isinstance(val, dict):
            buf += bytes([MAP]) + k + dump_map(val)
        elif isinstance(val, int):
            buf += bytes([INT]) + k + struct.pack("<i", val)
        else:
            buf += bytes([STR]) + k + str(val).encode() + b"\x00"
    buf.append(END)
    return bytes(buf)


def shortcut_appid(exe, name):
    """Steam's non-Steam appid: crc32(exe + name) with the top bit set, as signed int32."""
    crc = zlib.crc32((exe + name).encode()) | 0x80000000
    return struct.unpack("<i", struct.pack("<I", crc))[0]


def make_entry(name, exe, start_dir, launch_options):
    return {
        "appid": shortcut_appid(exe, name),
        "AppName": name,
        "Exe": exe,
        "StartDir": start_dir,
        "icon": "",
        "ShortcutPath": "",
        "LaunchOptions": launch_options,
        "IsHidden": 0,
        "AllowDesktopConfig": 1,
        "AllowOverlay": 1,
        "OpenVR": 0,
        "Devkit": 0,
        "DevkitGameID": "",
        "DevkitOverrideAppID": 0,
        "LastPlayTime": 0,
        "FlatpakAppID": "",
        "tags": {},
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("vdf")
    ap.add_argument("--name", required=True)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--start-dir", required=True)
    ap.add_argument("--launch-options", default="")
    a = ap.parse_args()

    if os.path.exists(a.vdf):
        with open(a.vdf, "rb") as f:
            raw = f.read()
        if raw:
            root, _ = parse_map(raw, 1 + len(b"shortcuts") + 1) if raw[0] == MAP else (None, 0)
            if root is None:
                sys.exit("shortcuts.vdf: unexpected format, refusing to modify")
            shutil.copy2(a.vdf, a.vdf + ".bak")
        else:
            root = {}
    else:
        root = {}

    # Quote exe/start dir the way Steam stores them.
    exe, start_dir = f'"{a.exe}"', f'"{a.start_dir}"'
    entry = make_entry(a.name, exe, start_dir, a.launch_options)

    existing = next((k for k, v in root.items() if v.get("AppName") == a.name), None)
    if existing is not None:
        entry["appid"] = root[existing].get("appid", entry["appid"])  # keep stable id (artwork, playtime)
        entry["LastPlayTime"] = root[existing].get("LastPlayTime", 0)
        root[existing] = entry
        action = "updated"
    else:
        idx = max((int(k) for k in root if k.isdigit()), default=-1) + 1
        root[str(idx)] = entry
        action = "added"

    out = bytes([MAP]) + b"shortcuts\x00" + dump_map(root) + bytes([END])
    tmp = a.vdf + ".tmp"
    with open(tmp, "wb") as f:
        f.write(out)
    os.replace(tmp, a.vdf)
    print(f"{action} shortcut '{a.name}'")


if __name__ == "__main__":
    main()
