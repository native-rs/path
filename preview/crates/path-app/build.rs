fn main() {
    println!("cargo::rustc-check-cfg=cfg(path_companions_sdk1)");
    for name in ["Path", "Peek", "Find", "Disk"] {
        let key = name.to_ascii_lowercase();
        println!("cargo:rerun-if-changed={key}.rc");
        println!("cargo:rerun-if-changed=../../assets/{key}.ico");
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            embed_resource::compile_for(format!("{key}.rc"), [name], embed_resource::NONE)
                .manifest_required()
                .expect("application icon");
        }
    }
}
