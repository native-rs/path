use serde_json::{Map, Value};
use std::{fmt::Write as _, fs, path::PathBuf};

const TOKENS: &str = "tokens/native-ui.v1.json";

fn main() {
    println!("cargo:rerun-if-changed={TOKENS}");
    let tokens: Value =
        serde_json::from_slice(&fs::read(TOKENS).expect("read native. Design tokens"))
            .expect("valid native. Design JSON");
    assert_eq!(tokens["schema_version"], 1, "unsupported Design schema");
    let mut out = String::new();
    writeln!(
        out,
        "pub const DESIGN_REVISION: &str = {:?};",
        tokens["revision"].as_str().expect("Design revision")
    )
    .unwrap();
    out.push_str("pub const LIGHT: Theme = Theme {\ncolors: Palette {\n");
    colors(&mut out, section(&tokens, "light"));
    out.push_str("},\nicons: IconTones {\n");
    colors(&mut out, section(&tokens, "icons"));
    out.push_str("},\nmetrics: Metrics {\n");
    numbers(&mut out, section(&tokens, "metrics"));
    out.push_str("},\n typography: Typography {\n");
    for (role, value) in section(&tokens, "type") {
        if let Some(text) = value.as_str() {
            writeln!(out, "{}: {text:?},", field(role)).unwrap();
        } else {
            number(&mut out, role, value);
        }
    }
    out.push_str("},\nmotion: Motion {\n");
    numbers(&mut out, section(&tokens, "motion"));
    out.push_str("},\n};\n");
    let path = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR")).join("design.rs");
    fs::write(path, out).expect("write native. Design Rust tokens");
}

fn colors(out: &mut String, properties: &Map<String, Value>) {
    for (role, value) in properties {
        let hex = value
            .as_str()
            .and_then(|v| v.strip_prefix('#'))
            .filter(|v| v.len() == 6)
            .expect("palette values are RGB hex");
        let color = u32::from_str_radix(hex, 16).expect("valid RGB hex");
        writeln!(out, "{}: Rgb::from_hex(0x{color:06x}),", field(role)).unwrap();
    }
}

fn section<'a>(tokens: &'a Value, name: &str) -> &'a Map<String, Value> {
    tokens[name]
        .as_object()
        .unwrap_or_else(|| panic!("missing Design section {name}"))
}

fn field(role: &str) -> &str {
    assert!(!role.is_empty() && role.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
    role
}

fn numbers(out: &mut String, properties: &Map<String, Value>) {
    for (role, value) in properties {
        number(out, role, value);
    }
}

fn number(out: &mut String, role: &str, value: &Value) {
    let value = value
        .as_u64()
        .and_then(|v| u16::try_from(v).ok())
        .expect("valid Design distance");
    writeln!(out, "{}: {value},", field(role)).unwrap();
}
