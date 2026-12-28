mod app;
mod bios;
mod bios_page;
mod board;
mod cli;
mod driver;
mod driver_page;
mod fand;
mod fans_page;
mod gpu;
mod hwmon;
mod instance;
mod root;
mod settings;
mod snapshot;
mod system;
mod tray;

fn main() -> Result<(), slint::PlatformError> {
    if cli::handle_args() {
        return Ok(());
    }
    app::run()
}
