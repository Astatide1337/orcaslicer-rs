//! The command-line program (`OrcaSlicer.cpp`).

mod assembly;
mod export;
mod export_3mf;
mod inspect;
mod models;
mod presets;
mod project;
mod report;
mod run;
mod settings;
mod slice;

fn main() {
    let args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    std::process::exit(run::main(args));
}
