//! `atmc` — the console companion of Advanced TaskManager. `atmc <command>` runs a command
//! (see `atmc help`); `atmc` alone opens the app. Ship it as `atm.com` next to `atm.exe` and
//! typing `atm ...` in a terminal uses it, while double-clicking `atm.exe` opens the window.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 || args[1].eq_ignore_ascii_case("gui") || args[1].eq_ignore_ascii_case("open") {
        std::process::exit(atm_core::cli::open_app(&args[1.min(args.len())..]));
    }
    std::process::exit(atm_core::cli::run(&args[1..]));
}
