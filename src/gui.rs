#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, target_os = "macos"))]
mod desktop;

#[cfg(any(windows, target_os = "macos"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    if let Some(code) = easytier_ui::remote::run_windows_direct_ip_helper() {
        std::process::exit(code);
    }
    #[cfg(target_os = "macos")]
    if easytier_ui::connection::run_macos_helper()? {
        return Ok(());
    }
    desktop::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() -> std::process::ExitCode {
    eprintln!("The desktop app supports Windows and macOS.");
    std::process::ExitCode::FAILURE
}
