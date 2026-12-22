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
# Both Bridge dependencies must resolve to the same local crates as Path.
bridge = (ROOT / "vendor/native-bridge/Cargo.toml").read_text(encoding="utf-8")
for crate in ("native-contracts", "native-window-chrome"):
    if f'{crate} = {{ path = "../native-sdk/crates/{crate}" }}' not in bridge:
        raise SystemExit(f"Bridge must share Path's single {crate} crate")
print("Shared UI, Design tokens, contract sources, Bridge, canonical native-fs: OK")
