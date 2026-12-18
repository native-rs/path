fn main() {
    println!("cargo::rustc-check-cfg=cfg(path_companions_sdk1)");
    println!("cargo::rustc-cfg=path_companions_sdk1");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    for (app, slug) in [("Peek", "peek"), ("Find", "find"), ("Disk", "disk")] {
        let path = format!("../assets/{slug}.ico");
        println!("cargo::rerun-if-changed={path}");
        println!("cargo::rerun-if-changed=build.rs");
        let icon =
            std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join(path);
        assert!(icon.is_file(), "missing icon: {}", icon.display());
        let icon = icon.to_str().expect("UTF-8 asset path").replace('\\', "/");
        let resource = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap())
            .join(format!("{slug}.rc"));
        let version = env!("CARGO_PKG_VERSION");
        let commas = format!("{},0", version.replace('.', ","));
        std::fs::write(
            &resource,
            format!(
                r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {commas}
PRODUCTVERSION {commas}
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "native."
      VALUE "FileDescription", "{app}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "native. {app}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "{slug}.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
            ),
        )
        .expect("write resources");
        embed_resource::compile_for(resource, [app], embed_resource::NONE)
            .manifest_required()
            .expect("application icon and PE version");
    }
}
