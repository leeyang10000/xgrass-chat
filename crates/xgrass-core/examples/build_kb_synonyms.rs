fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = xgrass_core::kb::synonyms::generator::run_from_args(args) {
        eprintln!("build-kb-synonyms: {error}");
        std::process::exit(1);
    }
}
