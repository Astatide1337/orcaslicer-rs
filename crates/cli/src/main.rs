//! The command-line program (`OrcaSlicer.cpp`).
// The release for Windows is no console program either, so no console opens with the window.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod assembly;
mod cache;
mod export;
mod export_3mf;
mod inspect;
mod models;
#[cfg(target_os = "linux")]
mod pipe;
#[cfg(not(target_os = "linux"))]
mod pipe {
    #[derive(Default, Debug)]
    pub struct Pipe;
    impl Pipe {
        pub fn start(_: &str) -> Self {
            Self
        }
        pub fn plate(&self, _: usize, _: usize) {}
        pub fn progress(&self, _: u32, _: &str) {}
        pub fn warning(&self, _: &str) {}
    }
}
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
