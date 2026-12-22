"""Compile the real icon request/lookup methods, substituting only their window and OS dependencies."""
import re
import subprocess
import tempfile
from pathlib import Path

src = Path("crates/rf-app/src/image_cache.rs").read_text(encoding="utf-8")
template = Path(__file__).with_name("cache.rs.in").read_text(encoding="utf-8")

def exactly_one(pattern):
    found = re.findall(pattern, src, flags=re.MULTILINE | re.DOTALL)
    if len(found) != 1:
        raise ValueError(f"Expected one method matching {pattern!r}, got {len(found)}")
    return found[0]

keys = exactly_one(r"^fn key_of\(.*?^\}\n\ntrait HashPart \{.*?^\}\nimpl<T: Hash> HashPart for T \{.*?^\}")
methods = [exactly_one(r"^    (?:pub )?fn " + name + r"\(.*?^    \}") for name in ("lookup", "native_icon", "shell_picture", "shell_icon_state")]
with tempfile.TemporaryDirectory() as tmp:
    source = Path(tmp) / "icon_cache_test.rs"
    binary = Path(tmp) / "icon_cache_test.exe"
    source.write_text(template.replace("/*KEYS*/", keys).replace("/*METHODS*/", "\n".join(methods)), encoding="utf-8")
    subprocess.run(["rustc", "--edition=2024", "-O", source, "-o", binary], check=True)
    subprocess.run([binary], check=True)
