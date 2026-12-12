use std::{env, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=assets/mark-res.o");
    println!("cargo:rerun-if-changed=assets/mark.res");
    let file = match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("gnu") => "assets/mark-res.o",
        Ok("msvc") => "assets/mark.res",
        _ => return,
    };
    let path = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(file);
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && path.is_file() {
        println!("cargo:rustc-link-arg-bin=Flow={}", path.display());
    }
}
