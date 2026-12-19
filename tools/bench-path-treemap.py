"""Compare the actual current disk-map layout with the v0.3.75 implementation.
Run from the repository root with Python 3, Git (v0.3.75 fetched), and rustc on PATH.
Times measure layout only: no disk scan, I/O, labels or GPU painting.
"""
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
MODULE = "crates/rf-core/src/treemap.rs"
BASELINE = "af8d908177c967fd505b0857f030ad5e9472051a"

def main():
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "base.rs").write_bytes(subprocess.check_output(
            ["git", "-C", str(ROOT), "show", f"{BASELINE}:{MODULE}"]))
        shutil.copyfile(ROOT / MODULE, work / "candidate.rs")
        shutil.copyfile(ROOT / "tools" / "bench-path-treemap.rs", work / "bench.rs")
        exe = work / "treemap-bench.exe"
        subprocess.run(["rustc", "--edition", "2024", "-Awarnings", "-O", "bench.rs", "-o", str(exe)], cwd=work, check=True)
        subprocess.run([str(exe)], cwd=work, check=True)

if __name__ == "__main__":
    main()
