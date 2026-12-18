"""Extract only published, hash-pinned portable Path files. Never launch Setup."""
import ctypes as C
import ctypes.util
import hashlib as H
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import sys

SETUP_SHA = 'bdd295adab2d2acebcce05e1d7655b0455e60ba69df5150e0c7a6501e6990e5b'
EXPECTED = {
    'current/Path.exe': (74236928,'42661e5bc0bfaa05b90c18f58ef93b41b312de093494b45d56b16c1e8a1f4c34'),
    'current/directlook.exe': (48723456,'4867db258633854cc955c2ce36ca388ebfb0fafdccf6423d83f2aaaec73b9dd3'),
    'data/settings.toml': (240,'866eb1b4f8a380a00becf9226fab2db869dfdc72973168dede08124ddde762d9'),
}
def ctypes_decode(dll,payload,cap):
    dll.ZSTD_decompress.argtypes=[C.c_void_p,C.c_size_t,C.c_void_p,C.c_size_t]
    dll.ZSTD_decompress.restype=C.c_size_t
    dll.ZSTD_isError.argtypes=[C.c_size_t]
    dll.ZSTD_isError.restype=C.c_uint
    output=C.create_string_buffer(cap)
    size=dll.ZSTD_decompress(output,len(output),payload,len(payload))
    if dll.ZSTD_isError(size):
        raise ValueError('Compressed payload did not decompress within size cap')
    return memoryview(output).cast('B')[:size]

def unpack(blob):
    if H.sha256(blob).hexdigest() != SETUP_SHA or len(blob)!=48390577:
        raise ValueError('Unexpected official Path Setup bytes')
    plen, mlen, digest, magic = struct.unpack_from('<QI32s8s', blob, len(blob)-52)
    if magic!=b'NATIVE\x01\0' or not (0<mlen<=65536 and 0<plen<len(blob)-52-mlen):
        raise ValueError('Invalid native-setup footer')
    manifest_start=len(blob)-52-mlen
    payload_start=manifest_start-plen
    if H.sha256(memoryview(blob)[payload_start:-52]).digest()!=digest:
        raise ValueError('Invalid native-setup body hash')
    spec=json.loads(blob[manifest_start:-52])
    if spec.get('version')!='0.3.72' or spec.get('exe','').replace('\\','/')!='current/Path.exe':
        raise ValueError('Wrong Path Setup manifest')
    payload=blob[payload_start:manifest_start]
    cap=180*1024*1024
    if os.name=='nt':
        root=Path(os.environ['ProgramFiles'])/'Git'/'mingw64'/'bin'
        libs=[root/'libzstd.dll',root/'libzstd-1.dll']
        library=next((x for x in libs if x.is_file()),None)
        if library is not None:
            add=os.add_dll_directory(str(root))
            dll=C.CDLL(str(library))
            view=ctypes_decode(dll,payload,cap)
        else:
            tool=Path(os.environ['ProgramFiles'])/'7-Zip'/'7z.exe'
            if not tool.is_file():
                raise OSError('Neither hosted Git libzstd nor hosted 7-Zip present; never launch Setup.')
            with tempfile.TemporaryDirectory(prefix='native-ab-zstd-') as tmp:
                raw=Path(tmp)/'payload.zst'
                raw.write_bytes(payload)
                with subprocess.Popen([str(tool),'x','-so','--',str(raw)],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL) as p:
                    out=p.stdout.read(cap+1)
                    if len(out)>cap:
                        p.kill()
                        raise ValueError('Decoded package exceeds the expected bound')
                    if p.wait(timeout=10)!=0:
                        raise ValueError('7-Zip could not decode compressed package body')
                view=memoryview(out)
    else:
        view=ctypes_decode(C.CDLL(C.util.find_library('zstd')),payload,cap)
    size=len(view)
    result={}
    offset=0
    while offset<size:
        namelen,=struct.unpack_from('<H',view,offset)
        offset+=2
        if not (0<namelen<1024 and offset+namelen+8<=size):
            raise ValueError('Invalid payload name length')
        name=bytes(view[offset:offset+namelen]).decode('utf-8').replace('\\','/')
        offset+=namelen
        n,=struct.unpack_from('<Q',view,offset)
        offset+=8
        if offset+n>size:
            raise ValueError('Truncated Path payload')
        if name in EXPECTED:
            content=view[offset:offset+n]
            if name in result or (n,H.sha256(content).hexdigest())!=EXPECTED[name]:
                raise ValueError('Wrong portable payload entry '+name)
            result[name]=content
        offset+=n
    if set(result)!=set(EXPECTED):
        raise ValueError('Missing portable input')
    return result

if __name__=='__main__':
    source,dest=sys.argv[1:]
    blob=sys.stdin.buffer.read() if source=='-' else Path(source).read_bytes()
    result=unpack(blob)
    if dest!='--check':
        root=Path(dest).resolve()
        root.mkdir(parents=True,exist_ok=False)
        for key,data in result.items():
            f=root/key
            f.parent.mkdir(exist_ok=True)
            with f.open('xb') as fd: fd.write(data)
        (root/'.portable').touch(exist_ok=False)
    for k,data in result.items():
        print(k,len(data),H.sha256(data).hexdigest())
