use std::path::PathBuf;

#[cfg(target_os = "windows")]
const SERVICE_NAME: &str = "RustRemoteDesktopHost";

#[cfg(target_os = "windows")]
pub fn service_data_dir() -> PathBuf {
    let base = std::env::var("PROGRAMDATA").unwrap_or_else(|_| r"C:\ProgramData".to_string());
    PathBuf::from(base).join("RustRemoteDesktop")
}

#[cfg(target_os = "windows")]
pub fn service_session_file() -> PathBuf {
    service_data_dir().join("session.json")
}

/// Writes the active session snapshot (OTP, tunnel, status) if `RUST_REMOTE_SESSION_FILE` is set.
pub fn write_session_snapshot(otp: &str, public_host: Option<&str>, public_port: Option<u16>) {
    let Ok(path_str) = std::env::var("RUST_REMOTE_SESSION_FILE") else {
        return;
    };
    let p = PathBuf::from(path_str.trim());
    if p.as_os_str().is_empty() {
        return;
    }
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let (prev_host, prev_port) = std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .map(|v| {
            (
                v.get("public_host").and_then(|x| x.as_str()).map(ToString::to_string),
                v.get("public_port").and_then(|x| x.as_u64()).map(|n| n as u16),
            )
        })
        .unwrap_or((None, None));
    let final_host = public_host.map(ToString::to_string).or(prev_host);
    let final_port = public_port.or(prev_port);
    let payload = serde_json::json!({
        "active": true,
        "version": env!("CARGO_PKG_VERSION"),
        "otp": otp,
        "public_host": final_host,
        "public_port": final_port,
        "updated_at": chrono::Utc::now().to_rfc3339(),
    });
    let _ = std::fs::write(&p, payload.to_string());
}

#[cfg(not(target_os = "windows"))]
pub fn handle_service_command(_action: &str) -> Result<(), String> {
    Err("Windows Service mode is only available on Windows (Linux/macOS use systemd/launchd).".to_string())
}

#[cfg(target_os = "windows")]
fn is_elevated() -> bool {
    use std::process::{Command, Stdio};
    Command::new("net")
        .args(["session"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn relaunch_elevated(action: &str) -> Result<(), String> {
    use std::process::Command;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_escaped = exe.display().to_string().replace('\'', "''");
    println!("Meminta izin Administrator (dialog Windows UAC) untuk `service {action}`...");
    let ps_cmd = format!(
        "$p = Start-Process -FilePath '{exe_escaped}' -ArgumentList 'service','{action}' -Verb RunAs -Wait -PassThru; exit $p.ExitCode"
    );
    let status = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps_cmd])
        .status()
        .map_err(|e| format!("Gagal membuka dialog UAC: {e}"))?;
    if !status.success() {
        return Err(format!(
            "Izin Administrator (UAC) ditolak atau `service {action}` gagal (exit {:?}).",
            status.code()
        ));
    }
    if action == "start" {
        if let Ok(raw) = std::fs::read_to_string(service_session_file()) {
            println!("{raw}");
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn handle_service_command(action: &str) -> Result<(), String> {
    if matches!(action, "install" | "uninstall" | "start" | "stop") && !is_elevated() {
        return relaunch_elevated(action);
    }
    match action {
        "install" => install_service(),
        "uninstall" => uninstall_service(),
        "start" => start_service(),
        "stop" => stop_service(),
        "status" => status_service(),
        "run" => run_service_dispatcher(),
        other => Err(format!("Unknown service action: {other}")),
    }
}

#[cfg(target_os = "windows")]
fn install_service() -> Result<(), String> {
    use std::process::Command;

    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let svc_dir = service_data_dir();
    std::fs::create_dir_all(&svc_dir)
        .map_err(|e| format!("Create {} failed (run terminal as Administrator!): {e}", svc_dir.display()))?;

    // Migrate current user's 2FA secret, TLS cert, enrolled devices & Auto-Discovery keys to machine-scoped DPAPI
    let user_state_path = crate::domain::registry::default_state_path();
    let svc_state_path = svc_dir.join("state.dpapi");
    if user_state_path.is_file() && user_state_path != svc_state_path {
        let state = crate::domain::registry::PersistedState::load(&user_state_path);
        unsafe {
            std::env::set_var("RUST_REMOTE_DPAPI_MACHINE", "1");
        }
        state.save(&svc_state_path)?;
        unsafe {
            std::env::remove_var("RUST_REMOTE_DPAPI_MACHINE");
        }
        println!(
            "Migrated existing 2FA + TLS + {} trusted device(s) to {}",
            state.trusted_devices.len(),
            svc_state_path.display()
        );
    }

    // Lock down %PROGRAMDATA%\RustRemoteDesktop\state.dpapi to SYSTEM & Administrators only
    let _ = Command::new("icacls")
        .args([
            &svc_state_path.display().to_string(),
            "/inheritance:r",
            "/grant:r",
            "SYSTEM:(F)",
            "Administrators:(F)",
        ])
        .status();

    let bin_path = format!("\"{}\" service run", exe.display());
    // Remove old registration if present
    let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
    let _ = Command::new("sc").args(["delete", SERVICE_NAME]).output();
    std::thread::sleep(std::time::Duration::from_millis(400));

    let out = Command::new("sc")
        .args([
            "create",
            SERVICE_NAME,
            "binPath=",
            &bin_path,
            "start=",
            "demand",
            "obj=",
            "LocalSystem",
            "DisplayName=",
            "Rust Remote Desktop 2FA Host (Winlogon/UAC)",
        ])
        .output()
        .map_err(|e| format!("sc create failed: {e}"))?;

    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Failed to install service (run PowerShell as Administrator!): {}",
            msg.trim()
        ));
    }

    println!("Windows Service '{SERVICE_NAME}' installed (LocalSystem -> Session-1 Winlogon/UAC capture enabled).");
    println!("Start it with: rust-remote-desktop-cli service start");
    Ok(())
}

#[cfg(target_os = "windows")]
fn uninstall_service() -> Result<(), String> {
    use std::process::Command;
    let _ = Command::new("sc").args(["stop", SERVICE_NAME]).output();
    let out = Command::new("sc")
        .args(["delete", SERVICE_NAME])
        .output()
        .map_err(|e| format!("sc delete: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        return Err(format!("Uninstall failed (run as Administrator): {}", msg.trim()));
    }
    let _ = std::fs::remove_file(service_session_file());
    println!("Windows Service '{SERVICE_NAME}' uninstalled.");
    Ok(())
}

#[cfg(target_os = "windows")]
fn start_service() -> Result<(), String> {
    use std::process::Command;
    let sess = service_session_file();
    let _ = std::fs::remove_file(&sess);
    let out = Command::new("sc")
        .args(["start", SERVICE_NAME])
        .output()
        .map_err(|e| format!("sc start: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        return Err(format!("Start service failed (run as Administrator): {}", msg.trim()));
    }
    println!("Starting Windows Service '{SERVICE_NAME}' (waiting for tunnel & session code)...");
    for _ in 0..30 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if let Ok(raw) = std::fs::read_to_string(&sess) {
            println!("{raw}");
            return Ok(());
        }
    }
    println!("Service started. Run `rust-remote-desktop-cli service status` shortly for session code.");
    Ok(())
}

#[cfg(target_os = "windows")]
fn stop_service() -> Result<(), String> {
    use std::process::Command;
    let out = Command::new("sc")
        .args(["stop", SERVICE_NAME])
        .output()
        .map_err(|e| format!("sc stop: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stdout).to_string()
            + &String::from_utf8_lossy(&out.stderr);
        return Err(format!("Stop service failed: {}", msg.trim()));
    }
    let _ = std::fs::remove_file(service_session_file());
    println!("Windows Service '{SERVICE_NAME}' stopped.");
    Ok(())
}

#[cfg(target_os = "windows")]
fn status_service() -> Result<(), String> {
    use std::process::Command;
    let out = Command::new("sc")
        .args(["query", SERVICE_NAME])
        .output()
        .map_err(|e| format!("sc query: {e}"))?;
    println!("{}", String::from_utf8_lossy(&out.stdout).trim());
    let sess = service_session_file();
    if let Ok(raw) = std::fs::read_to_string(&sess) {
        println!("Active Session: {raw}");
    }
    Ok(())
}

#[cfg(target_os = "windows")]
mod scm {
    use super::{SERVICE_NAME, service_data_dir, service_session_file};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityIdentification, SetTokenInformation, TOKEN_ALL_ACCESS,
        TokenPrimary, TokenSessionId,
    };
    use windows::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
    use windows::Win32::System::Services::{
        RegisterServiceCtrlHandlerW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
        SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
        SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING, SERVICE_STOPPED,
        SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
        StartServiceCtrlDispatcherW,
    };
    use windows::Win32::System::Threading::{
        CREATE_NO_WINDOW, CreateProcessAsUserW, GetCurrentProcess, OpenProcessToken,
        PROCESS_INFORMATION, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
    };
    use windows::core::{PCWSTR, PWSTR};

    static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
    static STATUS_HANDLE: Mutex<isize> = Mutex::new(0);

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn report_status(state: u32, controls: u32, exit_code: u32) {
        let h_raw = *STATUS_HANDLE.lock().unwrap();
        if h_raw == 0 {
            return;
        }
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE(state),
            dwControlsAccepted: controls,
            dwWin32ExitCode: exit_code,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: 3000,
        };
        unsafe {
            let _ = SetServiceStatus(SERVICE_STATUS_HANDLE(h_raw as _), &status);
        }
    }

    unsafe extern "system" fn ctrl_handler(ctrl: u32) {
        if ctrl == SERVICE_CONTROL_STOP || ctrl == SERVICE_CONTROL_SHUTDOWN {
            STOP_REQUESTED.store(true, Ordering::SeqCst);
            report_status(SERVICE_STOP_PENDING.0, 0, 0);
        }
    }

    fn spawn_session1_worker() -> Option<PROCESS_INFORMATION> {
        let exe = std::env::current_exe().ok()?;
        let session_id = unsafe { WTSGetActiveConsoleSessionId() };
        if session_id == 0xFFFF_FFFF {
            return None;
        }

        unsafe {
            std::env::set_var("RUST_REMOTE_STATE_DIR", service_data_dir());
            std::env::set_var("RUST_REMOTE_DPAPI_MACHINE", "1");
            std::env::set_var("RUST_REMOTE_SESSION_FILE", service_session_file());
        }

        let cmd_str = format!(
            "\"{}\" start --port 5900 --android-port 5901 --fps 20 --scale 0.60 --quality 50 --idle-min 0 --tunnel --tunnel-provider auto --json",
            exe.display()
        );
        let mut cmd_wide = to_wide(&cmd_str);
        let mut desktop_wide = to_wide(r"winsta0\default");

        unsafe {
            let mut proc_token = HANDLE::default();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut proc_token).is_err() {
                return None;
            }
            let mut dup_token = HANDLE::default();
            let dup_ok = DuplicateTokenEx(
                proc_token,
                TOKEN_ALL_ACCESS,
                None,
                SecurityIdentification,
                TokenPrimary,
                &mut dup_token,
            )
            .is_ok();
            let _ = CloseHandle(proc_token);
            if !dup_ok {
                return None;
            }

            let set_ok = SetTokenInformation(
                dup_token,
                TokenSessionId,
                (&session_id as *const u32) as *const std::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            )
            .is_ok();
            if !set_ok {
                let _ = CloseHandle(dup_token);
                return None;
            }

            let mut si = STARTUPINFOW::default();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = PWSTR(desktop_wide.as_mut_ptr());

            let mut pi = PROCESS_INFORMATION::default();
            let created = CreateProcessAsUserW(
                dup_token,
                PCWSTR::null(),
                PWSTR(cmd_wide.as_mut_ptr()),
                None,
                None,
                false,
                CREATE_NO_WINDOW,
                None,
                PCWSTR::null(),
                &si,
                &mut pi,
            )
            .is_ok();
            let _ = CloseHandle(dup_token);
            if created { Some(pi) } else { None }
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
        let name_wide = to_wide(SERVICE_NAME);
        let Ok(h) = (unsafe { RegisterServiceCtrlHandlerW(PCWSTR(name_wide.as_ptr()), Some(ctrl_handler)) }) else {
            return;
        };
        *STATUS_HANDLE.lock().unwrap() = h.0 as isize;
        report_status(SERVICE_START_PENDING.0, 0, 0);
        report_status(
            SERVICE_RUNNING.0,
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
            0,
        );

        let mut active_child: Option<PROCESS_INFORMATION> = None;
        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            if active_child.is_none() {
                active_child = spawn_session1_worker();
            }
            if let Some(pi) = active_child {
                let wait = unsafe { WaitForSingleObject(pi.hProcess, 1000) };
                if wait.0 == 0 {
                    // Worker exited -> clean up handles and respawn if service still running
                    unsafe {
                        let _ = CloseHandle(pi.hThread);
                        let _ = CloseHandle(pi.hProcess);
                    }
                    active_child = None;
                }
            } else {
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }

        if let Some(pi) = active_child {
            unsafe {
                let _ = TerminateProcess(pi.hProcess, 0);
                let _ = CloseHandle(pi.hThread);
                let _ = CloseHandle(pi.hProcess);
            }
        }
        let _ = std::fs::remove_file(service_session_file());
        report_status(SERVICE_STOPPED.0, 0, 0);
    }

    pub fn run_dispatcher() -> Result<(), String> {
        let mut name_wide = to_wide(SERVICE_NAME);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: PWSTR(name_wide.as_mut_ptr()),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW::default(),
        ];
        unsafe {
            StartServiceCtrlDispatcherW(table.as_ptr())
                .map_err(|e| format!("StartServiceCtrlDispatcherW (must be started by Windows SCM): {e}"))
        }
    }
}

#[cfg(target_os = "windows")]
fn run_service_dispatcher() -> Result<(), String> {
    scm::run_dispatcher()
}
