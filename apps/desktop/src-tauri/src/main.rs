fn main() {
    if let Err(error) = rust_rag_desktop::run() {
        eprintln!("rust-rag desktop failed to start: {error}");
        std::process::exit(1);
    }
}
