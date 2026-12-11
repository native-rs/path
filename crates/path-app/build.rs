fn main() {
    println!("cargo:rerun-if-changed=path.rc");
    println!("cargo:rerun-if-changed=../../assets/path.ico");
    println!("cargo:rerun-if-changed=../../assets/path-dark.ico");
    embed_resource::compile("path.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("compile Path resources");
}
