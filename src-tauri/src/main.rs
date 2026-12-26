#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().nth(1).as_deref() == Some(syssweep_lib::ai::hook::HOOK_ARG) {
        return syssweep_lib::ai::hook::run();
    }
    if let Some(code) = syssweep_lib::cli::run() {
        std::process::exit(code);
    }
    syssweep_lib::run()
}
