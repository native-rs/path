"""Repackage the *identical* six tested bytes, never build or execute an installer."""
import hashlib
import json
import re
import subprocess
import sys
import zipfile
from pathlib import Path


def sha(b):
    return hashlib.sha256(b).hexdigest()


def need(x, why):
    if not x:
        raise ValueError(why)


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", "repos/native-rs/path/actions/" + path]))


def main(source, destination):
    seal=json.loads((Path(__file__).parent / "sealed.json").read_text())
    run=api(f"runs/{seal['run']}")
    need(run["head_sha"] == seal["path_source"] and run["head_branch"]=="candidate/companions-light-038"
         and run["path"]==".github/workflows/standalone-companions-qa.yml" and run["conclusion"]=="success"
         and run["event"]=="push" and run["repository"]["full_name"]==run["head_repository"]["full_name"]=="native-rs/path","wrong producer")
    job=api(f"jobs/{seal['job']}")
    need(job["name"]=="verify" and job["conclusion"]=="success" and job["run_id"]==seal["run"], "wrong producer job")
    art=api(f"artifacts/{seal['artifact']}")
    need(not art["expired"] and art["workflow_run"]["id"]==seal["run"] and art["workflow_run"]["head_sha"]==seal["path_source"]
         and art["digest"]=="sha256:"+seal["zip_sha256"] and art["size_in_bytes"]==seal["zip_size"]
         and art["name"]=="standalone-companions-test-only-"+seal["path_source"], "wrong producer artifact")
    with source.open("xb") as f:
        subprocess.run(["gh","api",f"repos/native-rs/path/actions/artifacts/{seal['artifact']}/zip"],stdout=f,check=True)
    need(source.stat().st_size==seal["zip_size"] and 0<source.stat().st_size<64*1024**2 and sha(source.read_bytes())==seal["zip_sha256"],"wrong producer archive")
    dest=destination / "release-assets"; ev=destination / "evidence"
    dest.mkdir(parents=True,exist_ok=False); ev.mkdir(exist_ok=False)
    read=lambda z,p: json.loads(z.read(p).decode("utf-8-sig"))
    apps=seal["apps"]
    need(len(apps)==3 and {a["slug"] for a in apps}=={"peek","find","disk"},"unexpected component")
    with zipfile.ZipFile(source) as z:
        names=[e.filename for e in z.infolist() if not e.is_dir()]
        needed={"companion-outputs/proof.json","companion-clean/results.json","companion-upgrades/upgrade-results.json"}
        for a in apps:
            base=f"{a['slug'].title()}-Preview-Setup-0.1.3-x64.exe"
            needed.update("companion-outputs/"+base+k for k in ("",".sha256"))
        need(set(names)==needed and len(names)==len(needed),"unexpected archive contents")
        for n in needed:
            need(z.getinfo(n).file_size <= (32*1024**2 if n.endswith(".exe") else 65536), "oversized entry")
        build=read(z,"companion-outputs/proof.json"); clean=read(z,"companion-clean/results.json"); upgrades=read(z,"companion-upgrades/upgrade-results.json")
        need(build["path_commit"]==seal["path_source"] and build["sdk_pin"]==seal["sdk"] and build["setup_sdk"]==seal["setup_sdk"] and build["runtime_source"]==seal["runtime_source"] and build["design_pin"]==seal["design"],"source mismatch")
        rec={r["id"]:r for r in clean if r.get("step")=="installed-pe-receipt"}
        before={r["id"]:r for r in upgrades}
        need(len(rec)==3 and len(before)==3 and any(r.get("result")=="PASS" for r in clean),"missing install/upgrade proof")
        out=[]
        for a in apps:
            iid="native."+a["slug"]; r=rec[iid]; u=before[iid]; b=next(v for v in build["apps"] if v["slug"]==a["slug"])
            name=a["slug"].title()+"-Preview-Setup-0.1.3-x64.exe"
            need(u["commit"]==r["commit"]==seal["path_source"] and int(u["run_id"])==int(r["run_id"])==seal["run"],"wrong receipt run")
            need(u["same_root"] and u["arp_count"]==1 and u["from"]=="0.1.2" and u["to"]=="0.1.3","in-place upgrade not proven")
            need(r["setup"]==name==b["setup"] and r["setup_size"]==a["size"] and r["setup_sha256"]==a["sha256"]==b["sha256"]==u["setup_sha256"],"wrong setup")
            need(r["installed_sha256"]==a["exe_sha256"]==b["exe_sha256"]==u["installed_sha256"]
                 and r["installed_size"]==a["exe_size"]==u["installed_size"] and r["installed_manifest_sha256"]==a["info_sha256"]==b["info_sha256"]
                 and r["installed_manifest_size"]==a["info_size"],"installed identity mismatch")
            for ext,ln,d in (("",a["size"],a["sha256"]),(".sha256",a["sidecar_size"],a["sidecar_sha256"])):
                v=z.read("companion-outputs/"+name+ext)
                need(len(v)==ln and sha(v)==d and (not ext or v.decode("ascii").splitlines()==[a["sha256"]+"  "+name]),"asset mismatch")
                (dest/(name+ext)).write_bytes(v)
            out.append(dict(a,release_name=name,baseline_pe_sha256=u["old_pe_sha256"]))
        evidence={"schema":1,"kind":"review-only","path_source":seal["path_source"],"runtime_sdk":seal["sdk"],"setup_sdk":seal["setup_sdk"],"design":seal["design"],"apps":out,"source_run":seal["run"]}
        (ev/"build.json").write_text(json.dumps(evidence,indent=2)+"\n")
        (ev/"clean.json").write_text(json.dumps({"clean":clean,"upgrade012":upgrades},indent=2)+"\n")


if __name__ == "__main__":
    main(*(Path(x) for x in sys.argv[1:3]))
