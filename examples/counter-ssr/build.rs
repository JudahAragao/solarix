use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/page.rsx");
    let source = fs::read_to_string("src/page.rsx").expect("read page.rsx");
    let generated = solarix_compiler::compile(
        &source,
        "src/page.rsx",
        solarix_compiler::Target::Ssr,
    )
    .unwrap_or_else(|diagnostics| panic!("compiler diagnostics: {diagnostics:?}"));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("page.rs"), generated).expect("write generated page");
}
