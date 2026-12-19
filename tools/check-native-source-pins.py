"""Validate committed shared sources in a checkout; never downloads or writes anything."""
import json
import pathlib
import subprocess

ROOT = pathlib.Path(__file__).resolve().parents[1]
pins = json.loads((ROOT / "vendor/native-source-pins.json").read_text(encoding="utf-8"))
if pins["schema"] != 1:
    raise SystemExit("Unknown Native pin format")
for path, expected in pins["committed_git_objects"].items():
    actual = subprocess.check_output(["git", "rev-parse", "HEAD:" + path], cwd=ROOT, text=True).strip()
    if actual != expected:
        raise SystemExit(f"Unexpected source at {path}: {actual}; expected {expected}")
# One copy of the wire contract. Do not introduce Bridge's otherwise duplicate package into Cargo.lock.
bridge = (ROOT / "vendor/native-bridge/Cargo.toml").read_text(encoding="utf-8")
if 'native-contracts = { path = "../native-sdk/crates/native-contracts" }' not in bridge:
    raise SystemExit("Bridge must share Path's single native-contracts crate")
print("Shared UI, Design tokens, contract sources, Bridge, Path's native-fs extension: OK")
