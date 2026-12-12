"""On Windows, run: python tools/check-launch-paths.py path/to/Path.exe"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


def verify(binary, root):
    app = root / "Path.exe"
    shutil.copyfile(binary, app)
    config = root / "config"
    config.mkdir()
    (root / "Local").mkdir()
    (config / "settings.toml").write_text(
        "state_api = true\nauto_update = false\nquick_setup_closed = true\n"
        "catch_explorer_windows = false\ndirectlook_enabled = false\n"
        "run_in_background = false\ndock_enabled = false\n",
        encoding="utf-8",
    )
    env = dict(os.environ, RUSTYFILES_CONFIG_DIR=str(config), LOCALAPPDATA=str(root / "Local"),
               RUSTYFILES_INSTANCE=root.name, RUSTYFILES_NO_INDEX="1", RUSTYFILES_STATE_API="1")
    env.pop("RUSTYFILES_MULTI_INSTANCE", None)
    first, second = root / "Один", root / "Два"
    filename = "Отчёт 1.txt"
    for folder in (first, second):
        folder.mkdir()
        (folder / filename).write_text(folder.name, encoding="utf-8")
    extra = second / "Ещё одна папка"
    extra.mkdir()

    def expect(folder, selected=None):
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if owner.poll() is not None:
                raise RuntimeError(f"Path exited with code {owner.returncode}")
            state = subprocess.run([app, "--state"], env=env, capture_output=True, timeout=6)
            if state.returncode == 0:
                windows = json.loads(state.stdout).get("windows", [])
                if len(windows) == 1 and windows[0]["tabs"]:
                    tab = windows[0]["tabs"][windows[0]["active_tab"]]
                    if tab["path"] and Path(tab["path"]) == folder:
                        if selected is None or list(map(Path, tab["selection"])) == [selected]:
                            return
            time.sleep(0.15)
        raise AssertionError(f"Expected active folder {folder} and selection {selected}")

    owner = subprocess.Popen([app, "--select", filename], cwd=first, env=env)
    try:
        expect(first, first / filename)
        for args, folder, selection in [
            (["/select," + filename], second, second / filename),
            ([".", extra.name], extra, None),
            (["--select=" + str(first / filename)], first, first / filename),
        ]:
            subprocess.run([app, *args], cwd=second, env=env, timeout=15, check=True)
            expect(folder, selection)
    finally:
        if owner.poll() is None:
            owner.terminate()
        owner.wait(timeout=10)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="native-path-reveal-") as directory:
        verify(Path(sys.argv[1]).resolve(strict=True), Path(directory))
    print("Cold launch, forwarded selection, multiple folders and absolute paths passed.")
