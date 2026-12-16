"""Transient patch for the disposable test build only, not a feature or a release input."""
from pathlib import Path

def patch(path, before, after):
    p = Path(path)
    text = p.read_text(encoding="utf-8")
    if text.count(before) != 1:
        raise RuntimeError(f"Exact QA anchor not found in {p}")
    p.write_text(text.replace(before, after), encoding="utf-8")

root = "crates/rf-app/src/"
patch(root + "lib.rs",
    "        if pick.is_none() && !quick_search && !multi && !bar_preview && installer::preview_installed() {",
    """        // Disposable smoke only: exercise the existing offline fake state machine.
        let toast_qa = multi
            && std::env::var("PATH_QA_UPDATE_TOAST").as_deref() == Ok("1")
            && std::env::var("RUSTYFILES_FAKE_UPDATE").as_deref() == Ok("1")
            && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted")
            && std::env::var_os("PATH_CONFIG_DIR").is_some()
            && !installer::preview_installed();
        if toast_qa || (pick.is_none() && !quick_search && !multi && !bar_preview && installer::preview_installed()) {""")
patch(root + "installer.rs",
    '    set(State::Ready("9.9.9".into()));',
    '    set(State::Ready("9.9.9".into()));\n    log::warn!("PATH_QA: fake updater reached Ready 9.9.9");')
