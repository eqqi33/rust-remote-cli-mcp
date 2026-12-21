use std::io::{self, BufRead, Write};
use std::path::Path;

use serde_json::{Value, json};

use crate::application::server::{RemoteHostManager, StartOptions};
use crate::domain::totp::write_qr_png;

/// Runs a Model Context Protocol (MCP 2024-11-05) JSON-RPC 2.0 server over stdio.
/// All diagnostics/audit logs go strictly to stderr so stdout carries pure JSON-RPC lines.
pub fn run_mcp_stdio() -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut manager = RemoteHostManager::new();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("read stdin: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                writeln!(stdout, "{err_resp}").map_err(|e| e.to_string())?;
                stdout.flush().map_err(|e| e.to_string())?;
                continue;
            }
        };

        if let Some(resp) = handle_rpc_request(&mut manager, &req) {
            writeln!(stdout, "{resp}").map_err(|e| format!("write stdout: {e}"))?;
            stdout.flush().map_err(|e| format!("flush stdout: {e}"))?;
        }
    }

    manager.stop();
    Ok(())
}

pub fn handle_rpc_request(manager: &mut RemoteHostManager, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let id = id.unwrap();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "rust-remote-desktop-cli",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": tool_definitions()
            }
        })),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let (text, is_error) = dispatch_tool(manager, tool_name, &args);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "isError": is_error
                }
            }))
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        })),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "init_2fa",
            "description": "Initialize or retrieve this laptop's RFC 6238 2FA TOTP secret (encrypted via Windows DPAPI) and otpauth:// URI for Google Authenticator / Aegis / RustRemote Android.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "reset": { "type": "boolean", "description": "Generate a brand-new TOTP secret (invalidates old authenticator entries)", "default": false },
                    "qr_png_path": { "type": "string", "description": "Optional file path to export the 2FA TOTP QR code as a PNG image" }
                }
            }
        },
        {
            "name": "start_remote_session",
            "description": "Start the TLS 1.3 hardened remote desktop host (Play Store AVNC on vnc_port + Native Android Ed25519/2FA on android_port) and return IP, ports, OTP, and SHA-256 TLS fingerprint.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "port": { "type": "integer", "description": "VNC/AVNC TCP port (default 5900; 0 for random)", "default": 5900 },
                    "android_port": { "type": "integer", "description": "Native Android TLS/2FA port (default 5901; 0 for random)", "default": 5901 },
                    "fps": { "type": "integer", "description": "Target FPS 4..30 (default 15)", "default": 15 },
                    "scale": { "type": "number", "description": "Screen scale 0.4..1.0 (default 0.75)", "default": 0.75 },
                    "idle_min": { "type": "integer", "description": "Auto-shutdown idle timeout in minutes (default 30)", "default": 30 },
                    "one_shot": { "type": "boolean", "description": "Stop server after first session ends", "default": false },
                    "open_enrollment": { "type": "boolean", "description": "Also create a 5-minute Android enrollment QR immediately", "default": false },
                    "tunnel": { "type": "boolean", "description": "Open a public outbound TCP tunnel (rolling fallback: bore.pub -> cloudflared -> free.pinggy.io -> a.pinggy.io) so Android on 5G can connect without VPN", "default": false },
                    "tunnel_provider": { "type": "string", "description": "Preferred tunnel provider: auto (default rolling), bore, cloudflare, pinggy", "default": "auto" },
                    "qr_png_path": { "type": "string", "description": "Optional file path to export the Android enrollment QR code as PNG (when open_enrollment is true)" },
                    "max_auth_failures": { "type": "integer", "description": "Optional override for rate-limit max failed attempts (1..=50; defaults to saved setting, default 5)" },
                    "ban_minutes": { "type": "integer", "description": "Optional override for rate-limit IP ban duration in minutes (1..=1440; defaults to saved setting, default 10)" },
                    "restart": { "type": "boolean", "description": "Restart if already running", "default": false }
                }
            }
        },
        {
            "name": "create_enrollment_qr",
            "description": "Create a single-use 5-minute Android device enrollment token & QR JSON payload so a new Android phone can register its Ed25519 key + 2FA TOTP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ttl_secs": { "type": "integer", "description": "Enrollment window in seconds (default 300)", "default": 300 },
                    "qr_png_path": { "type": "string", "description": "Optional file path to export the enrollment QR code as a PNG image" }
                }
            }
        },
        {
            "name": "list_trusted_devices",
            "description": "List all Android devices enrolled and trusted to access this laptop.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "revoke_trusted_device",
            "description": "Revoke an enrolled Android device by its device_id so it can no longer connect.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "device_id": { "type": "string", "description": "The device_id to revoke" }
                },
                "required": ["device_id"]
            }
        },
        {
            "name": "stop_remote_session",
            "description": "Immediately stop the running remote desktop server and close all listening sockets.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "get_remote_status",
            "description": "Return current server status, ports, 2FA/device counts, TLS fingerprint, and recent audit logs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_otp": { "type": "boolean", "description": "Include active 8-char OTP (default false)", "default": false }
                }
            }
        },
        {
            "name": "rotate_otp",
            "description": "Generate a brand new 8-character OTP for the active session.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "configure_security",
            "description": "View or update persisted security settings: rate-limit (max_auth_failures, ban_minutes) and host-side opt-in locks for remote camera (allow_camera, default false) and Android-to-speaker talkback (allow_talkback, default false). Applies live.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "max_auth_failures": { "type": "integer", "description": "Max consecutive failed auth attempts before IP ban (1..=50, default 5)" },
                    "ban_minutes": { "type": "integer", "description": "IP ban duration in minutes (1..=1440, default 10)" },
                    "allow_camera": { "type": "boolean", "description": "Allow remote webcam viewing (default false; still requires Step-Up 2FA TOTP)" },
                    "allow_talkback": { "type": "boolean", "description": "Allow Android mic -> laptop speaker talkback (default false; still requires Step-Up 2FA TOTP)" }
                }
            }
        }
    ])
}

fn dispatch_tool(manager: &mut RemoteHostManager, name: &str, args: &Value) -> (String, bool) {
    match name {
        "init_2fa" => {
            let reset = args.get("reset").and_then(Value::as_bool).unwrap_or(false);
            let qr_png = args.get("qr_png_path").and_then(Value::as_str);
            match manager.init_2fa(reset) {
                Ok(mut info) => {
                    if let Some(p) = qr_png {
                        match write_qr_png(&info.otpauth_uri, Path::new(p), 10) {
                            Ok(saved) => info.qr_png_path = Some(saved),
                            Err(e) => return (format!("init_2fa qr png failed: {e}"), true),
                        }
                    }
                    (serde_json::to_string_pretty(&info).unwrap_or_default(), false)
                }
                Err(e) => (format!("init_2fa failed: {e}"), true),
            }
        }
        "start_remote_session" => {
            let opts = StartOptions {
                bind: args
                    .get("bind")
                    .and_then(Value::as_str)
                    .unwrap_or("0.0.0.0")
                    .to_string(),
                port: args.get("port").and_then(Value::as_u64).unwrap_or(5900) as u16,
                android_port: args
                    .get("android_port")
                    .and_then(Value::as_u64)
                    .unwrap_or(5901) as u16,
                fps: args.get("fps").and_then(Value::as_u64).unwrap_or(15) as u32,
                scale: args.get("scale").and_then(Value::as_f64).unwrap_or(0.75) as f32,
                jpeg_quality: 68,
                idle_min: args.get("idle_min").and_then(Value::as_u64).unwrap_or(30),
                one_shot: args
                    .get("one_shot")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                compat_vnc: false,
                open_enrollment: args
                    .get("open_enrollment")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                enable_tunnel: args
                    .get("tunnel")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                tunnel_provider: args
                    .get("tunnel_provider")
                    .and_then(Value::as_str)
                    .unwrap_or("auto")
                    .to_string(),
                max_auth_failures: args
                    .get("max_auth_failures")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32),
                ban_minutes: args.get("ban_minutes").and_then(Value::as_u64),
            };
            let restart = args
                .get("restart")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let qr_png = args.get("qr_png_path").and_then(Value::as_str);
            match manager.start(opts, restart) {
                Ok(mut info) => {
                    if let (Some(p), Some(enr)) = (qr_png, info.enrollment.as_mut()) {
                        match write_qr_png(&enr.qr_json, Path::new(p), 10) {
                            Ok(saved) => enr.qr_png_path = Some(saved),
                            Err(e) => return (format!("enrollment qr png failed: {e}"), true),
                        }
                    }
                    (serde_json::to_string_pretty(&info).unwrap_or_default(), false)
                }
                Err(e) => (format!("Failed to start remote session: {e}"), true),
            }
        }
        "create_enrollment_qr" => {
            let ttl = args
                .get("ttl_secs")
                .and_then(Value::as_u64)
                .unwrap_or(300)
                .clamp(30, 600);
            let qr_png = args.get("qr_png_path").and_then(Value::as_str);
            match manager.create_enrollment(ttl) {
                Ok(mut info) => {
                    if let Some(p) = qr_png {
                        match write_qr_png(&info.qr_json, Path::new(p), 10) {
                            Ok(saved) => info.qr_png_path = Some(saved),
                            Err(e) => return (format!("enrollment qr png failed: {e}"), true),
                        }
                    }
                    (serde_json::to_string_pretty(&info).unwrap_or_default(), false)
                }
                Err(e) => (e, true),
            }
        }
        "list_trusted_devices" => {
            let devices = manager.list_trusted_devices();
            (
                serde_json::to_string_pretty(&json!({ "devices": devices })).unwrap_or_default(),
                false,
            )
        }
        "revoke_trusted_device" => {
            let id = args.get("device_id").and_then(Value::as_str).unwrap_or("");
            match manager.revoke_trusted_device(id) {
                Ok(revoked) => (
                    serde_json::to_string_pretty(&json!({ "device_id": id, "revoked": revoked }))
                        .unwrap_or_default(),
                    false,
                ),
                Err(e) => (e, true),
            }
        }
        "stop_remote_session" => {
            let stopped = manager.stop();
            let res = json!({ "stopped": stopped, "active": false });
            (serde_json::to_string_pretty(&res).unwrap_or_default(), false)
        }
        "get_remote_status" => {
            let include_otp = args
                .get("include_otp")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let info = manager.status(include_otp);
            (serde_json::to_string_pretty(&info).unwrap_or_default(), false)
        }
        "rotate_otp" => match manager.rotate_otp() {
            Ok(info) => (serde_json::to_string_pretty(&info).unwrap_or_default(), false),
            Err(e) => (e, true),
        },
        "configure_security" => {
            let max_fails = args
                .get("max_auth_failures")
                .and_then(Value::as_u64)
                .map(|v| v as u32);
            let ban_mins = args.get("ban_minutes").and_then(Value::as_u64);
            let allow_cam = args.get("allow_camera").and_then(Value::as_bool);
            let allow_tb = args.get("allow_talkback").and_then(Value::as_bool);
            let language = args.get("language").and_then(Value::as_str).map(ToString::to_string);
            match manager.update_security_config(max_fails, ban_mins, allow_cam, allow_tb, language) {
                Ok(cfg) => (serde_json::to_string_pretty(&cfg).unwrap_or_default(), false),
                Err(e) => (format!("configure_security failed: {e}"), true),
            }
        }
        other => (format!("Unknown tool: {other}"), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_lifecycle_2fa_enrollment_start_rotate_stop() {
        let tmp = std::env::temp_dir().join(format!(
            "rust-remote-desktop-mcp-test-{}.dpapi",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let mut mgr = RemoteHostManager::with_state_path(tmp.clone());

        let init = handle_rpc_request(
            &mut mgr,
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "rust-remote-desktop-cli");

        let list = handle_rpc_request(
            &mut mgr,
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        )
        .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 9);

        let sec_res = handle_rpc_request(
            &mut mgr,
            &json!({
                "jsonrpc":"2.0","id":21,"method":"tools/call",
                "params":{"name":"configure_security","arguments":{"max_auth_failures":7,"ban_minutes":15}}
            }),
        )
        .unwrap();
        assert_eq!(sec_res["result"]["isError"], false);
        let sec_info: Value =
            serde_json::from_str(sec_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(sec_info["max_auth_failures"], 7);
        assert_eq!(sec_info["ban_minutes"], 15);

        let totp_res = handle_rpc_request(
            &mut mgr,
            &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"init_2fa","arguments":{}}}),
        )
        .unwrap();
        assert_eq!(totp_res["result"]["isError"], false);

        let start = handle_rpc_request(
            &mut mgr,
            &json!({
                "jsonrpc":"2.0","id":4,"method":"tools/call",
                "params":{"name":"start_remote_session","arguments":{"bind":"127.0.0.1","port":0,"android_port":0,"open_enrollment":true}}
            }),
        )
        .unwrap();
        assert_eq!(start["result"]["isError"], false);
        let start_info: Value =
            serde_json::from_str(start["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(start_info["active"], true);
        assert_eq!(start_info["totp_2fa_enabled"], true);
        assert!(start_info["enrollment"]["enroll_token"].as_str().is_some());

        let stop = handle_rpc_request(
            &mut mgr,
            &json!({
                "jsonrpc":"2.0","id":5,"method":"tools/call",
                "params":{"name":"stop_remote_session","arguments":{}}
            }),
        )
        .unwrap();
        let stop_info: Value =
            serde_json::from_str(stop["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(stop_info["stopped"], true);
        let _ = std::fs::remove_file(&tmp);
    }
}
