#![cfg_attr(not(test), windows_subsystem = "windows")]

#[path = "../controls/mod.rs"]
mod controls;
#[path = "../graphics/liquid_optics/mod.rs"]
mod liquid_optics;
#[path = "../glass_studio/mod.rs"]
mod glass_studio;

fn main() {
    if let Err(error) = glass_studio::run() {
        glass_studio::report_error(&error.to_string());
        std::process::exit(1);
    }
}
