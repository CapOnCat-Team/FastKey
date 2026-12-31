#![cfg_attr(not(test), windows_subsystem = "windows")]

mod correct;
mod desktop;
mod personal;
mod spell;
mod startup;
mod trainer;
mod tray;
mod wave;
mod worker;

fn main() {
    unsafe {
        use windows::Win32::UI::HiDpi::*;
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Err(error) = tray::run() {
        tray::message(
            &format!("Не удалось запустить FastKey.\n\n{error}"),
            windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
        );
    }
}
