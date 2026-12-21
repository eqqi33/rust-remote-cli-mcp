mod adapters;
mod application;
mod domain;
mod i18n;
mod infra;
mod protocol;

fn main() {
    // Enable Per-Monitor V2 DPI awareness so 125%/150% scaled Windows displays capture full screen without cropping
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    if let Err(e) = adapters::cli::run() {
        eprintln!("ERROR: {e}");
        std::process::exit(1);
    }
}
