fn main() {
    if let Err(error) = cargo_solarix::run_from_env() {
        eprintln!("solarix: {error}");
        std::process::exit(1);
    }
}
