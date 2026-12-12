#![windows_subsystem = "windows"]
#[path = "../tools/mod.rs"]
mod tools;
fn main() {
    tools::run(tools::Tool::Find);
}
