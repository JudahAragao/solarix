fn main() {
    if let Err(error) = solarix_cli::run_from_env() {
        eprintln!("solarix: {error}");
        std::process::exit(1);
    }
}
