"""Recover the exact, already-tested Windows PEs from an immutable prior candidate."""
import hashlib
import io
import json
import struct
import sys
from pathlib import Path
from compression import zstd

def need(v, msg):
    if not v: raise ValueError(msg)

def recover(staged, output):
    seal=json.loads((Path(__file__).parent/"sealed.json").read_text())
    output.mkdir(parents=True,exist_ok=False)
    for app in seal["apps"]:
        slug=app["slug"]; name=slug.title(); fn=f"{name}-Preview-Setup-0.1.3-x64.exe"
        data=(staged/"release-assets"/fn).read_bytes()
        need(len(data)==app["size"] and hashlib.sha256(data).hexdigest()==app["sha256"],"wrong predecessor")
        n, mlen, signature, magic=struct.unpack("<QI32s8s",data[-52:])
        mp=len(data)-52-mlen; pp=mp-n
        need(magic==b"NATIVE\x01\x00" and 0<mlen<4*1024**2 and 0<pp<mp,"invalid SDK package")
        need(hashlib.sha256(data[pp:-52]).digest()==signature,"damaged payload")
        found=False
        with zstd.open(io.BytesIO(data[pp:mp]),"rb") as stream:
            while length:=stream.read(2):
                k,=struct.unpack("<H",length); need(0<k<=120,"invalid name")
                fn=stream.read(k).decode("utf8"); size,=struct.unpack("<Q",stream.read(8))
                need(0<size<=24*1024**2,"oversized record")
                b=stream.read(size); need(len(b)==size,"truncated file")
                if fn==slug+".exe":
                    need(not found and size==app["exe_size"] and hashlib.sha256(b).hexdigest()==app["exe_sha256"],"new runtime must be byte-identical")
                    (output/(name+".exe")).write_bytes(b); found=True
        need(found,"runtime missing")
        print(name,app["exe_sha256"],"identical to tested runtime")
if __name__=="__main__":
    recover(*(Path(p) for p in sys.argv[1:3]))
