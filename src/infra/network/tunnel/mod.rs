pub mod parsers;
pub mod relay;

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use parsers::{
    parse_bore_connection_uuid, parse_bore_hello_port, parse_localhost_run_host,
    parse_localtunnel_json, parse_pinggy_tcp_url, parse_serveo_https_host,
    parse_trycloudflare_host, parse_tunnl_gg_host,
};
use relay::{
    SshTunnelSpec, hide_console_window, proxy_bore_stream, proxy_localtunnel_stream,
    spawn_ssh_tunnel,
};

/// Public outbound TCP/WSS tunnel with automatic rolling fallback across 6 zero-account networks (11 endpoints).
/// All traffic inside every tunnel remains end-to-end encrypted (TLS 1.3 + SHA-256 Pinning + Ed25519 + 2FA TOTP).
pub struct PublicTunnel {
    pub provider: String,
    pub public_host: String,
    pub public_port: u16,
    backend: TunnelBackend,
}

pub(crate) enum TunnelBackend {
    Socket {
        stop_flag: Arc<AtomicBool>,
    },
    Process {
        child: Child,
        askpass_path: Option<PathBuf>,
    },
}

impl Drop for PublicTunnel {
    fn drop(&mut self) {
        match &mut self.backend {
            TunnelBackend::Socket { stop_flag } => {
                stop_flag.store(true, Ordering::Relaxed);
            }
            TunnelBackend::Process {
                child,
                askpass_path,
            } => {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(p) = askpass_path {
                    let _ = fs::remove_file(p);
                }
            }
        }
    }
}

impl PublicTunnel {
    pub fn start(
        local_port: u16,
        provider_pref: &str,
        on_log: impl Fn(&str),
    ) -> Result<Self, String> {
        let order: Vec<&str> = match provider_pref.to_ascii_lowercase().as_str() {
            "bore" => vec!["bore"],
            "cloudflare" | "cloudflared" => vec!["cloudflare"],
            "pinggy" => vec!["pinggy_a", "pinggy_ap", "pinggy_free", "pinggy_eu", "pinggy_us"],
            "serveo" => vec!["serveo"],
            "localtunnel" | "loca.lt" | "lt" => vec!["localtunnel"],
            "localhost_run" | "localhost.run" | "lhr" => vec!["localhost_run"],
            "tunnl" | "tunnl_gg" | "tunnl.gg" => vec!["tunnl_gg"],
            _ => vec![
                "pinggy_a",
                "pinggy_ap",
                "cloudflare",
                "serveo",
                "localtunnel",
                "tunnl_gg",
                "localhost_run",
                "pinggy_free",
                "pinggy_eu",
                "pinggy_us",
                "bore",
            ],
        };

        let mut errors = Vec::new();
        let total = order.len();
        for (idx, p) in order.into_iter().enumerate() {
            let n = idx + 1;
            let attempt = match p {
                "bore" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: bore.pub:7835 (native Rust)"));
                    Self::try_bore("bore.pub", 7835, local_port)
                }
                "cloudflare" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: cloudflared (trycloudflare.com WSS)"));
                    Self::try_cloudflared(local_port)
                }
                "serveo" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: serveo.net (HTTPS/WSS)"));
                    Self::try_ssh_wss(
                        "serveo",
                        "serveo.net (WSS)",
                        "serveo.net",
                        Duration::from_secs(12),
                        local_port,
                        parse_serveo_https_host,
                    )
                }
                "localtunnel" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: localtunnel.me (loca.lt WSS, native Rust)"));
                    Self::try_localtunnel(local_port)
                }
                "tunnl_gg" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: proxy.tunnl.gg (tunnl.gg WSS)"));
                    Self::try_ssh_wss(
                        "tunnlgg",
                        "tunnl.gg (WSS)",
                        "proxy.tunnl.gg",
                        Duration::from_secs(12),
                        local_port,
                        parse_tunnl_gg_host,
                    )
                }
                "localhost_run" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: localhost.run (lhr.life WSS)"));
                    Self::try_ssh_wss(
                        "lhr",
                        "localhost.run (lhr.life WSS)",
                        "nokey@localhost.run",
                        Duration::from_secs(14),
                        local_port,
                        parse_localhost_run_host,
                    )
                }
                "pinggy_ap" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: ap.free.pinggy.io:443 (Asia-Pacific)"));
                    Self::try_pinggy("ap.free.pinggy.io", local_port)
                }
                "pinggy_free" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: free.pinggy.io:443 (Global)"));
                    Self::try_pinggy("free.pinggy.io", local_port)
                }
                "pinggy_a" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: a.pinggy.io:443 (Fastest)"));
                    Self::try_pinggy("a.pinggy.io", local_port)
                }
                "pinggy_eu" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: eu.free.pinggy.io:443 (Europe)"));
                    Self::try_pinggy("eu.free.pinggy.io", local_port)
                }
                "pinggy_us" => {
                    on_log(&format!("Tunnel try [{n}/{total}]: us.free.pinggy.io:443 (US)"));
                    Self::try_pinggy("us.free.pinggy.io", local_port)
                }
                _ => continue,
            };

            match attempt {
                Ok(t) => return Ok(t),
                Err(e) => {
                    on_log(&format!("Tunnel provider '{p}' unavailable: {e}"));
                    errors.push(format!("{p}: {e}"));
                }
            }
        }

        Err(format!("All tunnel providers failed: {}", errors.join(" | ")))
    }

    fn try_pinggy(relay_host: &str, local_port: u16) -> Result<Self, String> {
        let tag = relay_host.replace('.', "_");
        let target = format!("tcp@{relay_host}");
        let spec = SshTunnelSpec {
            tag: &tag,
            ssh_port: Some(443),
            connect_timeout_secs: 6,
            remote_bind_port: 0,
            target: &target,
            ready_timeout: Duration::from_secs(12),
        };
        let (public_host, public_port, child, askpass_path) =
            spawn_ssh_tunnel(&spec, local_port, parse_pinggy_tcp_url)?;
        Ok(Self {
            provider: format!("pinggy ({relay_host})"),
            public_host,
            public_port,
            backend: TunnelBackend::Process {
                child,
                askpass_path: Some(askpass_path),
            },
        })
    }

    fn try_ssh_wss(
        tag: &str,
        provider_label: &str,
        target: &str,
        ready_timeout: Duration,
        local_port: u16,
        parse_host: fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let spec = SshTunnelSpec {
            tag,
            ssh_port: None,
            connect_timeout_secs: 8,
            remote_bind_port: 80,
            target,
            ready_timeout,
        };
        let (public_host, public_port, child, askpass_path) =
            spawn_ssh_tunnel(&spec, local_port, move |line| {
                parse_host(line).map(|h| (h, 443))
            })?;
        Ok(Self {
            provider: provider_label.to_string(),
            public_host,
            public_port,
            backend: TunnelBackend::Process {
                child,
                askpass_path: Some(askpass_path),
            },
        })
    }

    fn try_bore(server_host: &str, server_port: u16, local_port: u16) -> Result<Self, String> {
        let addr = format!("{server_host}:{server_port}")
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolve failed: {e}"))?
            .next()
            .ok_or_else(|| "no address resolved".to_string())?;

        let mut ctrl = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
            .map_err(|e| format!("connect timeout: {e}"))?;
        let _ = ctrl.set_nodelay(true);
        let _ = ctrl.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = ctrl.set_write_timeout(Some(Duration::from_secs(5)));

        ctrl.write_all(b"{\"Hello\":0}\0")
            .map_err(|e| format!("write Hello: {e}"))?;
        ctrl.flush().map_err(|e| format!("flush Hello: {e}"))?;

        let mut reader = BufReader::new(ctrl);
        let mut line = Vec::new();
        reader
            .read_until(0, &mut line)
            .map_err(|e| format!("read Hello resp: {e}"))?;
        let text = String::from_utf8_lossy(&line)
            .trim_end_matches('\0')
            .to_string();
        let public_port = parse_bore_hello_port(&text)
            .ok_or_else(|| format!("unexpected bore Hello response: {text}"))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let bg_stop = Arc::clone(&stop_flag);
        let host_owned = server_host.to_string();

        thread::spawn(move || {
            let _ = reader.get_ref().set_read_timeout(Some(Duration::from_secs(2)));
            let mut msg_buf = Vec::new();
            while !bg_stop.load(Ordering::Relaxed) {
                msg_buf.clear();
                match reader.read_until(0, &mut msg_buf) {
                    Ok(0) => break,
                    Ok(_) => {
                        let s = String::from_utf8_lossy(&msg_buf)
                            .trim_end_matches('\0')
                            .to_string();
                        if let Some(uuid) = parse_bore_connection_uuid(&s) {
                            let h = host_owned.clone();
                            thread::spawn(move || {
                                let _ = proxy_bore_stream(&h, server_port, &uuid, local_port);
                            });
                        }
                    }
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            provider: format!("bore ({server_host})"),
            public_host: server_host.to_string(),
            public_port,
            backend: TunnelBackend::Socket { stop_flag },
        })
    }

    fn try_cloudflared(local_port: u16) -> Result<Self, String> {
        let bin = find_cloudflared_binary()
            .ok_or_else(|| "cloudflared not installed".to_string())?;
        let mut cmd = Command::new(bin);
        cmd.args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &format!("http://127.0.0.1:{local_port}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        hide_console_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|_| "cloudflared not installed".to_string())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "cloudflared stderr unavailable".to_string())?;

        let (tx, rx) = mpsc::channel::<String>();
        thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().map_while(Result::ok) {
                if let Some(host) = parse_trycloudflare_host(&line) {
                    let _ = tx.send(host);
                }
            }
        });

        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(host) => Ok(Self {
                provider: "cloudflare (trycloudflare.com)".to_string(),
                public_host: host,
                public_port: 443,
                backend: TunnelBackend::Process {
                    child,
                    askpass_path: None,
                },
            }),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                Err("cloudflared quick tunnel timed out".to_string())
            }
        }
    }

    fn try_localtunnel(local_port: u16) -> Result<Self, String> {
        let mut cmd = Command::new("curl");
        cmd.args(["-fsSL", "--max-time", "8", "https://localtunnel.me/?new"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        hide_console_window(&mut cmd);

        let output = cmd
            .output()
            .map_err(|e| format!("localtunnel.me curl failed: {e}"))?;
        if !output.status.success() {
            return Err(format!("localtunnel.me HTTP error ({})", output.status));
        }
        let body = String::from_utf8_lossy(&output.stdout).to_string();
        let (public_host, relay_port) = parse_localtunnel_json(&body)
            .ok_or_else(|| format!("unexpected localtunnel response: {body}"))?;

        let initial_remote = TcpStream::connect_timeout(
            &format!("localtunnel.me:{relay_port}")
                .to_socket_addrs()
                .map_err(|e| format!("localtunnel DNS: {e}"))?
                .find(|a| a.is_ipv4())
                .ok_or_else(|| "no IPv4 for localtunnel.me".to_string())?,
            Duration::from_secs(6),
        )
        .map_err(|e| format!("localtunnel relay connect: {e}"))?;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let mut first_opt = Some(initial_remote);
        for _ in 0..2 {
            let bg_stop = Arc::clone(&stop_flag);
            let pre = first_opt.take();
            thread::spawn(move || {
                let mut pre_sock = pre;
                while !bg_stop.load(Ordering::Relaxed) {
                    let remote = match pre_sock.take() {
                        Some(s) => Ok(s),
                        None => TcpStream::connect(("localtunnel.me", relay_port)),
                    };
                    match remote {
                        Ok(r) => {
                            let _ = r.set_nodelay(true);
                            let _ = proxy_localtunnel_stream(r, local_port, &bg_stop);
                        }
                        Err(_) => thread::sleep(Duration::from_secs(2)),
                    }
                }
            });
        }

        Ok(Self {
            provider: "localtunnel (loca.lt WSS)".to_string(),
            public_host,
            public_port: 443,
            backend: TunnelBackend::Socket { stop_flag },
        })
    }
}

fn find_cloudflared_binary() -> Option<PathBuf> {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let bundled = PathBuf::from(local)
            .join("RustRemoteDesktop")
            .join("bin")
            .join("cloudflared.exe");
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let bundled = PathBuf::from(home).join(".local").join("bin").join("cloudflared");
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    Some(PathBuf::from("cloudflared"))
}
