fn main() {
    if let Err(e) = komikku_rust_ui::run() {
        eprintln!("rust-ui prototype failed: {e}");
        std::process::exit(1);
    }
}
