"""Extract only the tested Path.exe from the native-setup bundle without running Setup."""

from compression import zstd
from hashlib import sha256
import io
import json
from pathlib import Path
import struct
import sys
import zipfile


def require(condition, message):
    if not condition:
        raise SystemExit(message)


archive, installer_sha, version, destination = sys.argv[1:]
exe_name = f"Path-Rebuilt-Preview-Setup-{version}.exe"
sidecar_name = f"{exe_name}.sha256"

with zipfile.ZipFile(archive) as z:
    require(sorted(z.namelist()) == sorted((exe_name, sidecar_name)), "Unexpected ZIP layout")
    sidecar = z.read(sidecar_name)
    require(sidecar.decode("ascii").splitlines() == [f"{installer_sha}  {exe_name}"], "Invalid checksum sidecar")
    setup = z.read(exe_name)
require(setup[:2] == b"MZ" and sha256(setup).hexdigest() == installer_sha, "Unexpected setup PE/digest")
footer_shape = struct.Struct("<QI32s8s")
footer = len(setup) - footer_shape.size
payload_len, manifest_len, body_sha, magic = footer_shape.unpack_from(setup, footer)
require(magic == b"NATIVE\x01\0" and 0 < manifest_len < 1_000_000 and 0 < payload_len < footer, "Invalid native setup footer")
manifest_start = footer - manifest_len
payload_start = manifest_start - payload_len
require(payload_start > 0 and sha256(setup[payload_start:footer]).digest() == body_sha, "Invalid native setup body hash")
manifest = json.loads(setup[manifest_start:footer])
require(
    (manifest["id"], manifest["version"], manifest["exe"], manifest["aumid"])
    == ("native.path", version, "current\\Path.exe", "native.Path.Rebuilt.Preview"),
    "Unexpected native setup identity/version",
)


def read_exact(reader, n):
    data = reader.read(n)
    require(len(data) == n, "Truncated native setup payload")
    return data


# The SDK's zstd stream consists of name length u16, UTF-8 name, size u64, contents.
# Never write any path taken from the payload, and inspect no executable other than Path.
path_exe = None
with zstd.ZstdFile(io.BytesIO(setup[payload_start:manifest_start]), "rb") as reader:
    while prefix := reader.read(2):
        require(len(prefix) == 2, "Truncated payload filename length")
        (name_len,) = struct.unpack("<H", prefix)
        require(0 < name_len <= 512, "Invalid payload filename length")
        name = read_exact(reader, name_len).decode("utf-8")
        (size,) = struct.unpack("<Q", read_exact(reader, 8))
        require(size <= 192 * 1024**2, "Unexpected payload member size")
        if name == "current/Path.exe":
            require(path_exe is None, "Duplicate Path.exe payload")
            path_exe = read_exact(reader, size)
        else:
            while size:
                n = min(size, 1024 * 1024)
                read_exact(reader, n)
                size -= n

require(path_exe is not None and path_exe[:2] == b"MZ", "Missing PE Path.exe in installer")
path = Path(destination)
path.parent.mkdir(parents=True, exist_ok=True)
with path.open("xb") as file:
    file.write(path_exe)
print(f"Extracted exact Path {version} payload SHA-256 {sha256(path_exe).hexdigest()}; setup was not executed")
