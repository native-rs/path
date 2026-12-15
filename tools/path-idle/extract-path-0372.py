#!/usr/bin/env python3
"""Extract the verified released Path, DirectLook and settings seed. Never run installer commands."""
import hashlib
import io
import json
from pathlib import Path
import struct
import sys
import zstandard

SETUP_SHA = "bdd295adab2d2acebcce05e1d7655b0455e60ba69df5150e0c7a6501e6990e5b"
PATH_SHA = "42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34"
FOOTER = struct.Struct("<QI32s8s")

def take(stream, n):
    data = stream.read(n)
    if len(data) != n:
        raise ValueError("Truncated native setup payload")
    return data

def extract(setup, output):
    if setup.stat().st_size != 48_390_577:
        raise ValueError("Not the exact published installer size")
    data = setup.read_bytes()
    if hashlib.sha256(data).hexdigest() != SETUP_SHA:
        raise ValueError("Not the exact published Setup SHA-256")
    packed_size, manifest_size, digest, magic = FOOTER.unpack_from(data, len(data)-FOOTER.size)
    if magic != b"NATIVE\x01\x00" or not 1 <= manifest_size <= 8192:
        raise ValueError("Unexpected setup footer")
    manifest_end = len(data)-FOOTER.size
    manifest_start = manifest_end-manifest_size
    payload_start = manifest_start-packed_size
    if not 0 < payload_start < manifest_start:
        raise ValueError("Unexpected setup payload bounds")
    if digest.hex() != "61376ef1dd2bf7cbfb83f2c4494ec6aac04d53bb5fbc98b931cc52a02ad90ca7" or hashlib.sha256(data[payload_start:manifest_end]).digest() != digest:
        raise ValueError("Setup footer digest mismatch")
    manifest = json.loads(data[manifest_start:manifest_end])
    if (manifest.get("id"), manifest.get("version"), manifest.get("exe"), manifest.get("arp")) != ("native.path","0.3.72","current\\Path.exe","native.Path.Rebuilt.Preview_is1"):
        raise ValueError("Unexpected manifest identity")
    with zstandard.ZstdDecompressor().stream_reader(io.BytesIO(data[payload_start:manifest_start])) as stream:
        seen = set()
        exe = None
        others = {}
        total = 0
        while raw := stream.read(2):
            if len(raw) != 2:
                raise ValueError("Unexpected end of packed member")
            name_size, = struct.unpack("<H",raw)
            if not 1 <= name_size <= 256:
                raise ValueError("Unexpected packed member name length")
            name = take(stream,name_size).decode("utf-8")
            size, = struct.unpack("<Q",take(stream,8))
            total += size
            if name in seen or len(seen) >= 16 or total > 160*1024*1024:
                raise ValueError("Unexpected packed member count or size")
            seen.add(name)
            if name == "current/Path.exe":
                if size != 74_236_928:
                    raise ValueError("Unexpected Path executable length")
                exe = take(stream,size)
            elif name in ("current/directlook.exe","data/settings.toml"):
                others[name] = take(stream,size)
            else:
                while size:
                    chunk = min(size,1024*1024)
                    take(stream,chunk)
                    size -= chunk
    if exe is None or hashlib.sha256(exe).hexdigest() != PATH_SHA:
        raise ValueError("Path executable digest mismatch")
    for member,filename,sha in (
        ("current/directlook.exe","directlook.exe","4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3"),
        ("data/settings.toml","release-settings.toml","866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9"),
    ):
        blob = others.get(member)
        if blob is None or hashlib.sha256(blob).hexdigest() != sha:
            raise ValueError(f"Unexpected official {member} digest")
        with output.with_name(filename).open("xb") as target:
            target.write(blob)
    with output.open("xb") as target:
        target.write(exe)
    print(json.dumps({"path_version":manifest["version"],"installer_sha256":SETUP_SHA,"path_sha256":PATH_SHA,
                      "mode":"payload-only; installer registration and integrations not executed"}))

if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit("extract-path-0372.py INSTALLER OUTPUT_PATH_EXE")
    extract(Path(sys.argv[1]),Path(sys.argv[2]))
