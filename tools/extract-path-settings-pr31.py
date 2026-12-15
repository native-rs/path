"""Read only the two exact Path PR #31 binaries. Do not execute Setup or unpack arbitrary paths."""

from compression import zstd
from hashlib import sha256
import io
import json
from pathlib import Path
import struct
import sys
import zipfile

ZIP_SHA = '1519aaed5ea85d17fd3be98b06e7d776c519f511d652a5cb93dc7a6628151de4'
SETUP_SHA = '5c9fcf15daeb85103c96db607f28758ac5616a289b864baab241997a22d23747'
BODY_SHA = 'be3d38c4ab393771b2695f17ec7e29bd031822aa195d3549a5f6a0f39310f0a7'
SETUP = 'Path-Rebuilt-Preview-Setup-0.3.72.exe'
PAYLOADS = {
    'current/Path.exe': (74_231_296, '9784e1752c4fc340fa04b73c82b37bce6dfe5a6532cf49bc8381926b41353848'),
    'current/directlook.exe': (48_757_248, 'a8b487e660f02b93256e889a912ca92320d3394fac2107f4fc04a645f014e9dd'),
}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def exact(reader, length):
    data = reader.read(length)
    require(len(data) == length, 'Truncated native setup payload')
    return data


def extract(archive, destination):
    require(archive.stat().st_size == 40_264_898 and sha256(archive.read_bytes()).hexdigest() == ZIP_SHA,
            'Not the exact original workflow ZIP')
    with zipfile.ZipFile(archive) as z:
        require(sorted(z.namelist()) == [SETUP, SETUP + '.sha256'], 'Unexpected ZIP members')
        require(z.getinfo(SETUP).file_size == 48_431_443 and z.getinfo(SETUP + '.sha256').file_size == 104,
                'Unexpected ZIP member size')
        require(z.read(SETUP + '.sha256').decode('ascii').splitlines() == [f'{SETUP_SHA}  {SETUP}'],
                'Unexpected installer sidecar')
        setup = z.read(SETUP)
    require(setup.startswith(b'MZ') and sha256(setup).hexdigest() == SETUP_SHA, 'Unexpected setup PE/digest')
    shape = struct.Struct('<QI32s8s')
    footer = len(setup) - shape.size
    payload_size, manifest_size, body_sha, magic = shape.unpack_from(setup, footer)
    manifest_at = footer - manifest_size
    payload_at = manifest_at - payload_size
    require(magic == b'NATIVE\x01\0' and 0 < manifest_size <= 8192 and 0 < payload_at < manifest_at < footer,
            'Unexpected native setup footer/ranges')
    require(body_sha.hex() == BODY_SHA and sha256(setup[payload_at:footer]).digest() == body_sha,
            'Unexpected setup body digest')
    manifest = json.loads(setup[manifest_at:footer])
    identity = tuple(manifest[k] for k in ('id', 'version', 'exe', 'aumid', 'arp'))
    require(identity == ('native.path', '0.3.72', 'current\\Path.exe', 'native.Path.Rebuilt.Preview', 'native.Path.Rebuilt.Preview_is1'),
            'Unexpected Path manifest identity')
    found = {}
    members = set()
    total = 0
    with zstd.ZstdFile(io.BytesIO(setup[payload_at:manifest_at]), 'rb') as r:
        while prefix := r.read(2):
            require(len(prefix) == 2, 'Truncated payload filename length')
            n, = struct.unpack('<H', prefix)
            require(0 < n <= 256, 'Unexpected payload filename length')
            name = exact(r, n).decode('utf-8')
            size, = struct.unpack('<Q', exact(r, 8))
            total += size
            require(name not in members and len(members) < 16 and total <= 160 * 1024**2,
                    'Unexpected payload member count or sizes')
            members.add(name)
            if name in PAYLOADS:
                expected_size, expected_digest = PAYLOADS[name]
                require(size == expected_size, 'Unexpected executable size')
                data = exact(r, size)
                require(data.startswith(b'MZ') and sha256(data).hexdigest() == expected_digest,
                        'Unexpected executable digest')
                found[name] = data
            else:
                while size:
                    block = min(size, 1024 * 1024)
                    exact(r, block)
                    size -= block
    require(found.keys() == PAYLOADS.keys(), 'Missing required executable payload')
    destination.mkdir(parents=True, exist_ok=False)
    for key, filename in (('current/Path.exe', 'Path.exe'), ('current/directlook.exe', 'directlook.exe')):
        with (destination / filename).open('xb') as f:
            f.write(found[key])
    print(json.dumps({'mode': 'verified payload only, Setup never executed', 'run': 49568692969,
                      'artifact': 16898450700, 'merge': 'eaeb856aa98c9d7a7bfcb8bd12923b371d3eb7f1',
                      'zip_sha256': ZIP_SHA, 'setup_sha256': SETUP_SHA,
                      'path_sha256': PAYLOADS['current/Path.exe'][1], 'directlook_sha256': PAYLOADS['current/directlook.exe'][1]}))


if __name__ == '__main__':
    require(len(sys.argv) == 3, 'Usage: extract-path-settings-pr31.py ARCHIVE OUTPUT_DIR')
    extract(*map(Path, sys.argv[1:]))
