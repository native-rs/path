#[cfg(windows)]
fn main() {
    use std::{env, fs, path::PathBuf};
    let version = include_str!("../../installer/preview-version.txt").trim();
    let template = include_str!("../rf-app/rustyfiles.rc");
    let icon = "../rf-app/assets/path.ico";
    println!("cargo:rerun-if-changed={icon}");
    println!("cargo:rerun-if-changed=../rf-app/rustyfiles.rc");
    println!("cargo:rerun-if-changed=../../installer/preview-version.txt");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let icon_dir = output.join("assets");
    fs::create_dir_all(&icon_dir).expect("create icon directory");
    fs::copy(icon, icon_dir.join("path.ico")).expect("copy Path icon");
    let rc = output.join("path.rc");
    let numbers = format!("{},0", version.replace('.', ","));
    fs::write(&rc, template.replace("0,1,0,0", &numbers).replace("0.1.0", version)).expect("write Path resources");
    embed_resource::compile(&rc, embed_resource::NONE).manifest_optional().expect("embed Path resources");
}

#[cfg(not(windows))]
fn main() {}
