use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../todo-list.rsx");
    let source = fs::read_to_string("../todo-list.rsx").expect("read todo source");
    let generated = solarix_compiler::compile(
        &source,
        "../todo-list.rsx",
        solarix_compiler::Target::Client,
    )
    .unwrap_or_else(|diagnostics| panic!("compiler diagnostics: {diagnostics:?}"));
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("todo.rs"), generated).expect("write generated todo");
}
