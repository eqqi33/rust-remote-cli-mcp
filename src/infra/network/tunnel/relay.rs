use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub struct SshTunnelSpec<'a> {
    pub tag: &'a str,
    pub ssh_port: Option<u16>,
    pub connect_timeout_secs: u16,
    pub remote_bind_port: u16,
    pub target: &'a str,
    pub ready_timeout: Duration,
}

pub fn hide_console_window(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = cmd;
}

/// Spawns a non-interactive SSH reverse tunnel using an empty `SSH_ASKPASS` helper
/// and waits until `parse_line` extracts `(public_host, public_port)` from stdout.
pub fn spawn_ssh_tunnel<F>(
    spec: &SshTunnelSpec<'_>,
    local_port: u16,
    parse_line: F,
) -> Result<(String, u16, Child, PathBuf), String>
where
    F: Fn(&str) -> Option<(String, u16)> + Send + 'static,
{
    let askpass_path = create_empty_askpass(spec.tag)?;
    let null_known_hosts = if cfg!(windows) { "NUL" } else { "/dev/null" };

    let mut args = vec!["-T".to_string()];
    if let Some(p) = spec.ssh_port {
        args.push("-p".to_string());
        args.push(p.to_string());
    }
    args.extend([
        "-o".to_string(),
        "StrictHostKeyChecking=no".to_string(),
        "-o".to_string(),
        format!("UserKnownHostsFile={null_known_hosts}"),
        "-o".to_string(),
        format!("ConnectTimeout={}", spec.connect_timeout_secs),
        "-o".to_string(),
        "ServerAliveInterval=30".to_string(),
        "-o".to_string(),
        "ServerAliveCountMax=3".to_string(),
        "-R".to_string(),
        format!("{}:127.0.0.1:{local_port}", spec.remote_bind_port),
        spec.target.to_string(),
    ]);

    let mut cmd = Command::new("ssh");
    cmd.args(&args)
        .env("SSH_ASKPASS", &askpass_path)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_console_window(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("spawn ssh ({}): {e}", spec.target))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| format!("ssh stdout unavailable ({})", spec.target))?;

    let (tx, rx) = mpsc::channel::<(String, u16)>();
    thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Some(endpoint) = parse_line(&line) {
                let _ = tx.send(endpoint);
            }
        }
    });

    match rx.recv_timeout(spec.ready_timeout) {
        Ok((host, port)) => Ok((host, port, child, askpass_path)),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&askpass_path);
            Err(format!("timed out waiting for {}", spec.target))
        }
    }
}

pub fn create_empty_askpass(tag: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        let p = std::env::temp_dir().join(format!(
            "rust-remote-askpass-{}-{tag}.bat",
            std::process::id()
        ));
        fs::write(&p, "@echo off\r\necho.\r\n").map_err(|e| format!("write askpass helper: {e}"))?;
        Ok(p)
    }
    #[cfg(not(target_os = "windows"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = std::env::temp_dir().join(format!(
            "rust-remote-askpass-{}-{tag}.sh",
            std::process::id()
        ));
        fs::write(&p, "#!/bin/sh\necho \"\"\n").map_err(|e| format!("write askpass helper: {e}"))?;
        fs::set_permissions(&p, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("chmod askpass helper: {e}"))?;
        Ok(p)
    }
}

/// Shared bidirectional TCP relay used by pure-Rust `bore` and `localtunnel` tunnel workers.
pub fn relay_bidirectional(mut remote: TcpStream, mut local: TcpStream) -> Result<(), String> {
    let mut r_read = remote.try_clone().map_err(|e| e.to_string())?;
    let mut l_write = local.try_clone().map_err(|e| e.to_string())?;
    let t1 = thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        while let Ok(n) = r_read.read(&mut buf) {
            if n == 0 || l_write.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = l_write.shutdown(Shutdown::Write);
    });
    let mut buf = [0u8; 16 * 1024];
    while let Ok(n) = local.read(&mut buf) {
        if n == 0 || remote.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = remote.shutdown(Shutdown::Write);
    let _ = t1.join();
    Ok(())
}

pub fn proxy_bore_stream(
    server_host: &str,
    server_port: u16,
    uuid: &str,
    local_port: u16,
) -> Result<(), String> {
    let mut remote = TcpStream::connect((server_host, server_port))
        .map_err(|e| format!("bore accept connect: {e}"))?;
    let _ = remote.set_nodelay(true);
    let accept_msg = format!("{{\"Accept\":\"{uuid}\"}}\0");
    remote
        .write_all(accept_msg.as_bytes())
        .map_err(|e| format!("bore write Accept: {e}"))?;
    remote.flush().map_err(|e| format!("bore flush: {e}"))?;

    let local = TcpStream::connect(("127.0.0.1", local_port))
        .map_err(|e| format!("bore local connect: {e}"))?;
    let _ = local.set_nodelay(true);
    relay_bidirectional(remote, local)
}

pub fn proxy_localtunnel_stream(
    mut remote: TcpStream,
    local_port: u16,
    stop_flag: &Arc<AtomicBool>,
) -> Result<(), String> {
    // Wait until the relay sends the first byte before opening a local session socket
    let _ = remote.set_read_timeout(Some(Duration::from_secs(2)));
    let mut first = [0u8; 4096];
    let first_n = loop {
        if stop_flag.load(Ordering::Relaxed) {
            return Ok(());
        }
        match remote.read(&mut first) {
            Ok(0) => return Ok(()),
            Ok(n) => break n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("localtunnel wait: {e}")),
        }
    };
    let _ = remote.set_read_timeout(None);

    let mut local = TcpStream::connect(("127.0.0.1", local_port))
        .map_err(|e| format!("localtunnel local connect: {e}"))?;
    let _ = local.set_nodelay(true);
    local
        .write_all(&first[..first_n])
        .map_err(|e| format!("localtunnel write first: {e}"))?;
    relay_bidirectional(remote, local)
}
