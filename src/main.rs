fn main() {
    if let Err(e) = lqosync::settings::require_root() {
        eprintln!("{e}");
        std::process::exit(1);
    }
    eprintln!("usage: lqosync <command>");
}
