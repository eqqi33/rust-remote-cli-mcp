use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::adapters::mcp;
use crate::application::server::{RemoteHostManager, StartOptions, print_qr_block};
use crate::domain::totp::write_qr_png;
use crate::i18n::{self, Lang};
use crate::infra::platform::service;

#[derive(Parser)]
#[command(
    name = "rust-remote-desktop-cli",
    version,
    about = "CLI & MCP server for TLS 1.3 hardened remote desktop with 2FA TOTP, Ed25519 device enrollment, Play Store AVNC support & native Android client"
)]
struct Cli {
    /// Override CLI display language for this invocation (en | id)
    #[arg(long, global = true)]
    lang: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Initialize or show 2FA TOTP secret & QR code for this laptop (encrypted with Windows DPAPI)
    Init2fa {
        /// Force-reset the TOTP secret (invalidates old authenticator entries)
        #[arg(long, default_value_t = false)]
        reset: bool,

        /// Export the 2FA TOTP QR code directly to a PNG image file
        #[arg(long)]
        qr_png: Option<PathBuf>,

        /// Print JSON instead of ASCII QR banner
        #[arg(long, default_value_t = false)]
        json: bool,
    },

    /// Manage enrolled & trusted Android devices
    Devices {
        #[command(subcommand)]
        action: DeviceAction,
    },

    /// View or update persisted security settings (rate-limit + host-side camera/talkback locks)
    Config {
        /// Maximum consecutive failed auth attempts before IP ban (1..=50, default: 5)
        #[arg(long)]
        max_auth_failures: Option<u32>,

        /// IP ban duration in minutes after hitting rate limit (1..=1440, default: 10)
        #[arg(long)]
        ban_minutes: Option<u64>,

        /// Host-side opt-in for remote webcam viewing (true/false, default: false; requires Step-Up 2FA)
        #[arg(long)]
        allow_camera: Option<bool>,

        /// Host-side opt-in for Android mic -> laptop speaker talkback (true/false, default: false; requires Step-Up 2FA)
        #[arg(long)]
        allow_talkback: Option<bool>,

        /// Set persisted CLI display language (en | id)
        #[arg(long)]
        set_lang: Option<String>,

        /// Print JSON output
        #[arg(long, default_value_t = false)]
        json: bool,
    },

    /// Start the hardened remote desktop server (VNC/AVNC + Native Android 2FA)
    Start {
        /// VNC/AVNC TCP port (default: 5900)
        #[arg(short, long, default_value_t = 5900)]
        port: u16,

        /// Native Android TLS 1.3 + Ed25519 + 2FA port (default: 5901)
        #[arg(long, default_value_t = 5901)]
        android_port: u16,

        /// Bind address (default: 0.0.0.0)
        #[arg(short, long, default_value = "0.0.0.0")]
        bind: String,

        /// Target frames per second (4..30, default: 20)
        #[arg(long, default_value_t = 20)]
        fps: u32,

        /// Framebuffer scale factor for mobile bandwidth (0.35..1.0, default: 0.60)
        #[arg(long, default_value_t = 0.60)]
        scale: f32,

        /// JPEG quality for Android stream (25..90, default: 50)
        #[arg(long, default_value_t = 50)]
        quality: u8,

        /// Auto-shutdown after N minutes of no connected client (default: 30)
        #[arg(long, default_value_t = 30)]
        idle_min: u64,

        /// Open a 5-minute Android enrollment QR immediately on startup
        #[arg(long, default_value_t = false)]
        enroll: bool,

        /// Open a public outbound TCP tunnel (rolling fallback: bore.pub -> cloudflared -> pinggy)
        #[arg(long, default_value_t = false)]
        tunnel: bool,

        /// Tunnel provider: auto (rolling fallback), bore, cloudflare, pinggy
        #[arg(long, default_value = "auto")]
        tunnel_provider: String,

        /// Export the Android enrollment QR code directly to a PNG image file (used with --enroll)
        #[arg(long)]
        qr_png: Option<PathBuf>,

        /// Exit immediately after one remote session finishes
        #[arg(long, default_value_t = false)]
        one_shot: bool,

        /// Allow plaintext VNC Auth fallback (NOT recommended, default: false)
        #[arg(long, default_value_t = false)]
        compat_vnc: bool,

        /// Override rate-limit max failed attempts for this session (1..=50; defaults to saved config)
        #[arg(long)]
        max_auth_failures: Option<u32>,

        /// Override rate-limit IP ban duration in minutes for this session (1..=1440; defaults to saved config)
        #[arg(long)]
        ban_minutes: Option<u64>,

        /// Emit connection details as JSON
        #[arg(long, default_value_t = false)]
        json: bool,
    },

    /// Run as a Model Context Protocol (MCP 2024-11-05) stdio server for AI agents
    Mcp,

    /// Manage Windows LocalSystem Service (captures Lock Screen PIN / Winlogon & UAC prompts)
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
}

#[derive(Subcommand)]
enum ServiceAction {
    /// Install Windows Service (run as Administrator; migrates 2FA + enrolled devices)
    Install,
    /// Uninstall Windows Service
    Uninstall,
    /// Start Windows Service and display live session code
    Start,
    /// Stop Windows Service
    Stop,
    /// Show Windows Service state and live rotated session code
    Status,
    /// Internal entry point invoked by Windows SCM
    Run,
}

#[derive(Subcommand)]
enum DeviceAction {
    /// List all enrolled & trusted Android devices
    List,
    /// Revoke a trusted Android device by its device_id
    Revoke { device_id: String },
}

pub fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let global_lang = cli.lang.as_deref();
    match cli.command {
        Commands::Init2fa {
            reset,
            qr_png,
            json,
        } => run_init_2fa(reset, qr_png, json, global_lang),
        Commands::Devices { action } => run_devices(action, global_lang),
        Commands::Config {
            max_auth_failures,
            ban_minutes,
            allow_camera,
            allow_talkback,
            set_lang,
            json,
        } => run_config(
            max_auth_failures,
            ban_minutes,
            allow_camera,
            allow_talkback,
            set_lang.or_else(|| cli.lang.clone()),
            json,
        ),
        Commands::Start {
            port,
            android_port,
            bind,
            fps,
            scale,
            quality,
            idle_min,
            enroll,
            tunnel,
            tunnel_provider,
            qr_png,
            one_shot,
            compat_vnc,
            max_auth_failures,
            ban_minutes,
            json,
        } => run_cli_start(
            StartOptions {
                bind,
                port,
                android_port,
                fps,
                scale,
                jpeg_quality: quality,
                idle_min,
                one_shot,
                compat_vnc,
                open_enrollment: enroll,
                enable_tunnel: tunnel,
                tunnel_provider,
                max_auth_failures,
                ban_minutes,
            },
            qr_png,
            json,
            global_lang,
        ),
        Commands::Mcp => mcp::run_mcp_stdio(),
        Commands::Service { action } => {
            let act = match action {
                ServiceAction::Install => "install",
                ServiceAction::Uninstall => "uninstall",
                ServiceAction::Start => "start",
                ServiceAction::Stop => "stop",
                ServiceAction::Status => "status",
                ServiceAction::Run => "run",
            };
            service::handle_service_command(act)
        }
    }
}

fn run_init_2fa(
    reset: bool,
    qr_png: Option<PathBuf>,
    json_mode: bool,
    lang_override: Option<&str>,
) -> Result<(), String> {
    let mut manager = RemoteHostManager::new();
    let lang = Lang::resolve(lang_override, &manager.get_language())?;
    let s = i18n::strings(lang);
    let mut info = manager.init_2fa(reset)?;
    if let Some(path) = qr_png {
        let saved = write_qr_png(&info.otpauth_uri, &path, 10)?;
        info.qr_png_path = Some(saved);
    }
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&info).unwrap_or_default());
    } else {
        println!("============================================================");
        println!(
            "  {} — {} ({})",
            s.totp_header,
            info.host,
            if info.newly_created {
                s.totp_newly_created
            } else {
                s.totp_already_registered
            }
        );
        println!("============================================================");
        println!("  Base32 Secret : {}", info.totp_secret_b32);
        println!("  otpauth URI   : {}", info.otpauth_uri);
        println!("  DPAPI Store   : {}", info.state_path);
        if let Some(p) = &info.qr_png_path {
            println!("  QR PNG Saved  : {p}");
        }
        println!("  {}", s.totp_scan_hint);
        print_qr_block("2FA TOTP QR", &info.otpauth_uri);
        println!("============================================================");
    }
    Ok(())
}

fn run_devices(action: DeviceAction, lang_override: Option<&str>) -> Result<(), String> {
    let mut manager = RemoteHostManager::new();
    let lang = Lang::resolve(lang_override, &manager.get_language())?;
    let s = i18n::strings(lang);
    match action {
        DeviceAction::List => {
            let devs = manager.list_trusted_devices();
            if devs.is_empty() {
                println!("{}", s.devices_empty);
            } else {
                for d in devs {
                    println!(
                        "- {} | id={} | enrolled={} | last_seen={}",
                        d.name, d.device_id, d.enrolled_at, d.last_seen
                    );
                }
            }
        }
        DeviceAction::Revoke { device_id } => {
            if manager.revoke_trusted_device(&device_id)? {
                println!("{} {device_id} {}", s.device_revoked_prefix, s.device_revoked_suffix);
            } else {
                println!("{} {device_id} {}", s.device_not_found_prefix, s.device_not_found_suffix);
            }
        }
    }
    Ok(())
}

fn run_config(
    max_auth_failures: Option<u32>,
    ban_minutes: Option<u64>,
    allow_camera: Option<bool>,
    allow_talkback: Option<bool>,
    language: Option<String>,
    json_mode: bool,
) -> Result<(), String> {
    let mut manager = RemoteHostManager::new();
    let cfg = manager.update_security_config(
        max_auth_failures,
        ban_minutes,
        allow_camera,
        allow_talkback,
        language,
    )?;
    let lang = Lang::parse(&cfg.language).unwrap_or(Lang::Id);
    let s = i18n::strings(lang);
    if json_mode {
        println!("{}", serde_json::to_string_pretty(&cfg).unwrap_or_default());
    } else {
        println!("============================================================");
        println!("  {}", s.config_header);
        println!("============================================================");
        println!("  Max Auth Failures : {} {}", cfg.max_auth_failures, s.config_attempts);
        println!("  Ban Duration      : {} {}", cfg.ban_minutes, s.config_minutes);
        println!(
            "  Allow Camera      : {} ({})",
            if cfg.allow_camera { s.config_on } else { s.config_off_locked },
            s.config_requires_stepup
        );
        println!(
            "  Allow Talkback    : {} ({})",
            if cfg.allow_talkback { s.config_on } else { s.config_off_locked },
            s.config_requires_stepup
        );
        println!("  {:17} : {}", s.config_language_label, lang.display_name());
        println!("  State Store       : {}", cfg.state_path);
        println!("============================================================");
    }
    Ok(())
}

fn run_cli_start(
    opts: StartOptions,
    qr_png: Option<PathBuf>,
    json_mode: bool,
    lang_override: Option<&str>,
) -> Result<(), String> {
    let mut manager = RemoteHostManager::new();
    let lang = Lang::resolve(lang_override, &manager.get_language())?;
    let s = i18n::strings(lang);
    let mut info = manager.start(opts, true)?;
    if let (Some(path), Some(enr)) = (qr_png, info.enrollment.as_mut()) {
        let saved = write_qr_png(&enr.qr_json, &path, 10)?;
        enr.qr_png_path = Some(saved);
    }
    let otp = info.otp.as_deref().unwrap_or("");
    service::write_session_snapshot(otp, info.public_host.as_deref(), info.public_port);

    if json_mode {
        println!("{}", serde_json::to_string(&info).unwrap_or_default());
    } else {
        println!("============================================================");
        println!("  rust-remote-desktop-cli v{}", info.version);
        println!("============================================================");
        println!("  Security       : {}", info.security);
        println!("  Host / IP      : {}", info.lan_ip);
        if let (Some(ph), Some(pp)) = (&info.public_host, info.public_port) {
            let prov = info.tunnel_provider.as_deref().unwrap_or("tunnel");
            println!("  Public 5G Addr : {ph}:{pp} ({prov})");
        }
        println!("  VNC/AVNC Port  : {} (OTP 8-ch: {otp} {})", info.vnc_port, s.start_vnc_or_totp);
        println!("  Android Port   : {} (TLS 1.3 + Ed25519 + 6-digit TOTP)", info.android_port);
        println!(
            "  2FA TOTP       : {}",
            if info.totp_2fa_enabled { s.start_2fa_active } else { s.start_2fa_off }
        );
        println!("  Trusted Phones : {}", info.trusted_device_count);
        println!("  SHA-256 FP     : {}", info.tls_sha256_fingerprint);
        println!(
            "  Idle Limit     : {} min | Anti-Bruteforce: {} fails -> {}m ban",
            info.idle_timeout_min, info.max_auth_failures, info.ban_minutes
        );
        if let Some(enr) = &info.enrollment {
            println!("------------------------------------------------------------");
            println!(
                "  {} ({} {}s):",
                s.start_enrollment_active, s.start_valid_secs, enr.expires_in_secs
            );
            println!("  Token   : {}", enr.enroll_token);
            println!("  QR JSON : {}", enr.qr_json);
            if let Some(p) = &enr.qr_png_path {
                println!("  QR PNG  : {p}");
            }
            print_qr_block("ANDROID ENROLLMENT QR", &enr.qr_json);
        }
        println!("============================================================");
    }

    manager.wait_until_stopped();
    Ok(())
}
