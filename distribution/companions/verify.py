"""Read-only companion distribution verifier. Never execute installers or publish.

Run inside the exact checkout reviewed by a maintainer. Only explicitly named files
are written, in a new directory. No archive member controls a destination path.
"""
import argparse
import hashlib
import json
import re
import subprocess
import tempfile
import zipfile
from pathlib import Path


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def api(path):
    return json.loads(subprocess.check_output(["gh", "api", path]))


def unpack(manifest, package, output):
    require(package.stat().st_size == manifest["source"]["size"], "wrong archive length")
    require(sha(package.read_bytes()) == manifest["source"]["sha256"], "wrong archive digest")
    version = manifest["version"]
    expected = {f"{app}-Preview-Setup-{version}-x64.exe{ext}"
                for app in ("Peek", "Find", "Disk") for ext in ("", ".sha256")}
    require(set(manifest["assets"]) == expected, "wrong family or asset count in manifest")
    contents = {}
    with zipfile.ZipFile(package) as z:
        names = [e.filename for e in z.infolist() if not e.is_dir()]
        trusted = {"release-assets/" + n for n in expected} | {"evidence/build.json", "evidence/clean.json"}
        require(len(names) == len(trusted) and set(names) == trusted, "unexpected or duplicate archive member")
        for name in sorted(expected):
            info = z.getinfo("release-assets/" + name)
            spec = manifest["assets"][name]
            require(info.file_size == spec["bytes"] and 0 < info.file_size < 64 * 1024**2, "wrong file length")
            data = z.read(info)
            require(sha(data) == spec["sha256"], "wrong file digest: " + name)
            contents[name] = data
        for name in expected:
            if name.endswith(".exe"):
                require(contents[name].startswith(b"MZ"), "not a Windows EXE")
                require(contents[name+".sha256"].decode("ascii").splitlines() ==
                        [f"{sha(contents[name])}  {name}"], "bad sidecar: " + name)
        require(z.getinfo("evidence/build.json").file_size < 65536, "oversized evidence")
        evidence = json.loads(z.read("evidence/build.json"))
        for k, v in (("path_source",manifest["path_commit"]),("runtime_sdk",manifest["runtime_sdk"]),
                     ("setup_sdk",manifest["setup_sdk"]),("design",manifest["design"])):
            require(evidence.get(k) == v, "wrong evidence " + k)
        rows = evidence["apps"]
        require(len(rows) == 3 and {row["release_name"] for row in rows} ==
                {n for n in expected if n.endswith(".exe")}, "wrong tested apps")
        for row in rows:
            require(row["size"] == len(contents[row["release_name"]]) and
                    row["sha256"] == sha(contents[row["release_name"]]), "app proof mismatch")
    output.mkdir(exist_ok=False)
    for name in sorted(expected):
        with (output / name).open("xb") as f:
            f.write(contents[name])
    print("Verified six exact files; no release or tag was written.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("manifest", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    m = json.loads(args.manifest.read_text())
    require(m["schema"] == 1 and re.fullmatch(r"light-v\d+\.\d+\.\d+",m["tag"]) and
            re.fullmatch(r"\d+\.\d+\.\d+",m["version"]), "invalid manifest identity")
    src = m["source"]
    is_v012 = m["version"] == "0.1.2" or m["tag"] == "light-v0.3.7"
    is_v013 = m["version"] == "0.1.3" or m["tag"] == "light-v0.3.8"
    if is_v013:
        require((m["tag"], m["version"], src["repository"], src["workflow"]) ==
                ("light-v0.3.8", "0.1.3", "native-rs/path", ".github/workflows/companion-candidate.yml"),
                "0.1.3 requires the exact-file Windows companion proof")
    elif is_v012:
        require((m["tag"], m["version"], src["repository"], src["workflow"]) ==
                ("light-v0.3.7", "0.1.2", "native-rs/sdk", ".github/workflows/companion-012-final-proof.yml"),
                "0.1.2 requires the consolidated exact-file Windows proof")
    else:
        require((src["repository"],src["workflow"]) in {
            ("native-rs/sdk",".github/workflows/companion-distribution-dry-run.yml"),
            ("native-rs/path",".github/workflows/companion-candidate.yml")}, "unexpected producer")
    base = f"repos/{src['repository']}/actions"
    run = api(f"{base}/runs/{int(src['run'])}")
    require(run["head_sha"] == src["commit"] and run["path"] == src["workflow"] and
            run["repository"]["full_name"] == src["repository"] and
            run["head_repository"]["full_name"] == src["repository"] and
            run["event"] in {"push", "workflow_dispatch"} and run["conclusion"] == "success", "wrong/unproven producer run")
    jobs = api(f"{base}/runs/{int(src['run'])}/jobs?per_page=100")["jobs"]
    if is_v013:
        required = {"package","exercise-final-files (normal)","exercise-final-files (locked)",
                    "exercise-final-files (modified)","exercise-final-files (foreign)",
                    "exercise-current-sdk (normal)","exercise-current-sdk (locked)"}
        require(run["head_branch"] == "qa/companion-013-final-proof" and
                len(jobs) == len(required) and {j["name"] for j in jobs if j["conclusion"] == "success"} == required,
                "0.1.3 requires exact successful legacy/current-SDK, locked/retry, modified, and foreign-file tests")
    elif is_v012:
        required = {"package", "exercise-final-files (nsis, normal)", "exercise-final-files (nsis, locked)",
                    "exercise-final-files (nsis, modified)", "exercise-final-files (sdk, normal)",
                    "exercise-final-files (sdk, locked)"}
        require(len(jobs) == len(required) and {j["name"] for j in jobs if j["conclusion"] == "success"} == required,
                "all six final-proof jobs must have passed")
    else:
        required = {"package","exercise-final-files (normal)","exercise-final-files (locked)","exercise-final-files (modified)"}
        require(required <= {j["name"] for j in jobs if j["conclusion"] == "success"}, "missing Windows final-file proof")
    listed = api(f"{base}/runs/{int(src['run'])}/artifacts?per_page=100")["artifacts"]
    matching = [a for a in listed if a["id"] == src["artifact"]]
    require(len(matching) == 1, "no unique artifact attached to the passing run")
    artifact = matching[0]
    require(artifact["workflow_run"]["id"] == src["run"] and
            artifact["workflow_run"]["head_sha"] == src["commit"] and
            artifact["name"] == src["name"] and not artifact["expired"] and
            artifact["digest"] == "sha256:"+src["sha256"] and artifact["size_in_bytes"] == src["size"] and
            0 < src["size"] < 64*1024**2, "wrong/expired artifact")
    latest = api("repos/native-rs/path/releases/latest")
    require(latest["tag_name"] == m["expected_full_latest"] and not latest["draft"] and not latest["prerelease"],
            "full Path Latest changed; review first")
    if is_v012 or is_v013:
        require(api(f"repos/native-rs/path/commits/{latest['tag_name']}")["sha"] == m["expected_full_commit"],
                "full Path Latest target changed; review first")
    require(api(f"repos/native-rs/path/commits/{m['path_commit']}")["sha"] == m["path_commit"], "unknown target")
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "known.zip"
        with path.open("xb") as f:
            subprocess.run(["gh","api",f"{base}/artifacts/{int(src['artifact'])}/zip"],stdout=f,check=True)
        unpack(m,path,args.dest)


if __name__ == "__main__":
    main()
