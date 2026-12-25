use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../ui/src/page.rsx");
    let output = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(output.join("ssr_page.html"), solarix_example_server::render_page())
        .expect("write SSR page fixture");
}
