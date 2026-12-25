use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../form.rsx");
    let source = fs::read_to_string("../form.rsx").expect("read form source");
    let generated = solarix_compiler::compile(
        &source,
        "../form.rsx",
        solarix_compiler::Target::Client,
    )
    .unwrap_or_else(|diagnostics| panic!("compiler diagnostics: {diagnostics:?}"));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("form.rs"), generated).expect("write generated form");
}
