use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=path.rc");
    println!("cargo:rerun-if-changed=../../assets/path.ico");
    println!("cargo:rerun-if-changed=../../assets/path-dark.ico");
    let version = env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let number = [
        env::var("CARGO_PKG_VERSION_MAJOR").expect("major version"),
        env::var("CARGO_PKG_VERSION_MINOR").expect("minor version"),
        env::var("CARGO_PKG_VERSION_PATCH").expect("patch version"),
        "0".into(),
    ]
    .join(",");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory"));
    fs::write(
        out.join("path-version.h"),
        format!("#define PATH_VERSION_NUM {number}\n#define PATH_VERSION_STR \"{version}\"\n"),
    )
    .expect("write Path version resource");
    embed_resource::compile("path.rc", embed_resource::ParamsIncludeDirs([&out]))
        .manifest_optional()
        .expect("compile Path resources");
}
