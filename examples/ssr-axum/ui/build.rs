use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src/page.rsx");
    let source = fs::read_to_string("src/page.rsx").expect("read shared page");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    for (target, name) in [
        (solarix_compiler::Target::Client, "page_client.rs"),
        (solarix_compiler::Target::Ssr, "page_ssr.rs"),
    ] {
        let generated = solarix_compiler::compile(&source, "src/page.rsx", target)
            .unwrap_or_else(|diagnostics| panic!("compiler diagnostics: {diagnostics:?}"));
        fs::write(output.join(name), generated).expect("write generated page");
    }
}
