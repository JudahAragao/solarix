use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/counter.rsx");
    let source = fs::read_to_string("src/counter.rsx").expect("read counter.rsx");
    let generated = solarix_compiler::compile(
        &source,
        "src/counter.rsx",
        solarix_compiler::Target::Client,
    )
    .unwrap_or_else(|diagnostics| panic!("compiler diagnostics: {diagnostics:?}"));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("counter.rs"), generated).expect("write generated counter");
}
