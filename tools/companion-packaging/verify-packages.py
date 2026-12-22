"""Verify the sealed SDK test packages without running their installers."""
import hashlib
import io
import json
import re
import struct
import sys
from pathlib import Path
from compression import zstd

def digest(data):
    return hashlib.sha256(data).hexdigest()

def require(condition, reason):
    if not condition:
        raise ValueError(reason)

def read_exact(reader, n):
    value = reader.read(n)
    require(len(value) == n, "truncated entry")
    return value

def main(folder, contract_path, build_proof, source_commit):
    contract = json.loads(contract_path.read_text(encoding="utf-8-sig"))
    proof = json.loads((folder / "proof.json").read_text(encoding="utf-8-sig"))
    expected_bins = json.loads(build_proof.read_text(encoding="utf-8-sig"))
    expected_names = {a["slug"] for a in contract["apps"]}
    require(expected_names == {"peek", "find", "disk"}, "expected exactly the companions")
    require(len(proof["apps"]) == len(expected_names), "incomplete proof")
    require(proof["path_commit"] == source_commit and re.fullmatch(r"[a-f0-9]{40}", source_commit), "wrong review commit")
    require(proof["sdk_pin"] == contract["source"]["sdk"], "wrong SDK")
    require(proof["setup_sdk"] == contract["source"]["setup_sdk"] and proof["runtime_source"] == contract["source"]["runtime_source"],"wrong installer or original payload revision")
    require(proof["design_pin"] == contract["source"]["design"], "wrong Design")
    require(proof["contract_sha256"] == digest(contract_path.read_bytes()), "wrong contract digest")
    original_body=json.loads((contract_path.parent.parent/"companion-repack"/"sealed.json").read_text())
    old={x["slug"]:x for x in original_body["apps"]}
    require(original_body["path_source"]==proof["runtime_source"] and original_body["sdk"]==proof["sdk_pin"] and original_body["design"]==proof["design_pin"],"runtime receipt provenance was replaced")
    produced = {p.name for p in folder.glob("*.exe")}
    expected = set()
    for app in contract["apps"]:
        r = app["recipe"]; slug = app["slug"]
        entry, = [e for e in proof["apps"] if e["slug"] == slug]
        require(entry["exe_sha256"]==old[slug]["exe_sha256"] and entry["info_sha256"]==old[slug]["info_sha256"], "only the installer, not an installed app or metadata, may change")
        name = f"{r['name']}-Preview-Setup-{r['version']}-x64.exe"
        expected.add(name)
        require(entry["setup"] == name, "candidate installer basename must match its release receipt")
        data = (folder/name).read_bytes()
        n, mlen, signature, magic = struct.unpack("<QI32s8s", data[-52:])
        require(magic == b"NATIVE\x01\x00" and 0 < mlen < 4*1024*1024 and 0 < n < len(data)-mlen-52, "invalid SDK trailer")
        manifest_pos = len(data)-52-mlen
        payload_pos = manifest_pos-n
        require(digest(data[:payload_pos]) == proof["setup_sha256"], "wrong packer PE")
        require(digest(data[payload_pos:-52]) == signature.hex(), "SDK signature mismatch")
        require(digest(data) == entry["sha256"], "wrong setup digest")
        require((folder/(name+".sha256")).read_text().strip() == f"{entry['sha256']}  {name}", "wrong sidecar")
        manifest=json.loads(data[manifest_pos:-52])
        for key in ("id","name","version","summary","exe","dir","arp","display"):
            require(manifest[key] == r[key], "manifest mismatch: " + key)
        for key in ("files","register","unregister","registry","keys","commands","obsolete","links","keep"):
            require(not manifest.get(key), "unexpected install action: "+key)
        require(not manifest.get("patient") and not manifest.get("aumid"), "unexpected install attributes")
        staged = folder/"inputs"/slug
        expect_files = {r["exe"],"native.json","gpui-apache.txt","rustyfiles.txt","THIRD_PARTY_NOTICES.md","inter-OFL.txt","fluent-icons-MIT.txt","gpui-input-NOTICE.txt"}
        seen=set()
        # SDK emits an unbounded-size Zstandard stream; parse records incrementally, not via a zip assumption.
        with zstd.open(io.BytesIO(data[payload_pos:manifest_pos]), "rb") as stream:
            while ns := stream.read(2):
                k,=struct.unpack("<H",ns); require(0 < k <= 120,"invalid name")
                fn=read_exact(stream,k).decode("utf8")
                require(fn in expect_files and fn not in seen, "unexpected file "+fn)
                seen.add(fn)
                length,=struct.unpack("<Q",read_exact(stream,8)); require(0 < length < 200*1024*1024,"invalid length")
                file_hash=hashlib.sha256(); rem=length
                while rem:
                    part=read_exact(stream,min(rem,1024*1024)); file_hash.update(part); rem-=len(part)
                with (staged/fn).open("rb") as src:
                    require(file_hash.hexdigest() == hashlib.file_digest(src,"sha256").hexdigest(),"payload contents differ: "+fn)
                if fn == r["exe"]: require(file_hash.hexdigest() == expected_bins[r["name"]].lower() == entry["exe_sha256"], "payload is not the source-build PE")
                if fn == "native.json": require(file_hash.hexdigest() == entry["info_sha256"], "metadata differs")
        require(seen == expect_files,"payload incomplete")
        notices=(staged/"THIRD_PARTY_NOTICES.md").read_text(encoding="utf-8-sig")
        for link in re.findall(r"\]\(([^)]+)\)",notices):
            require(link.startswith("https://") or link in seen,"dead local notice link: "+link)
        meta=json.loads((staged/"native.json").read_bytes())
        require(meta['schema']==1 and meta['id']==r['id'] and meta['version']==r['version'] and meta['intents']==[app['intent']], "intent mismatch")
        print(name, entry['sha256'], "payload files:", len(seen))
    require(expected == produced,"extra/missing packages")
if __name__ == "__main__":
    main(*(Path(x) for x in sys.argv[1:4]),sys.argv[4])
