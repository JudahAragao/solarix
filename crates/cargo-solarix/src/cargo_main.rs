//! `cargo-solarix` binary entry point.
//!
//! Installed as `cargo-solarix` on PATH, this enables the `cargo solarix`
//! subcommand, following the same convention as `cargo-dioxus`,
//! `cargo-sycamore` and `cargo-yew`.

fn main() {
    if let Err(error) = cargo_solarix::run_from_env() {
        eprintln!("solarix: {error}");
        std::process::exit(1);
    }
}
