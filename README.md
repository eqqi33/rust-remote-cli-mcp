# rust-remote-desktop-cli (v0.9.3) + Android 2FA Client (v0.5.1)

[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Open Source](https://img.shields.io/badge/Open%20Source-Contributions%20Welcome-blue.svg)](CONTRIBUTING.md)

Open-source cross-platform (**Windows 10/11**, **Linux X11/Wayland**, **macOS CoreGraphics**) CLI-first & **MCP-enabled** TLS 1.3 remote desktop host written in pure Rust, paired with a slim Kotlin Compose Android client (`android/`) and Play Store **AVNC** compatibility.

---

## Key Features

- **Dual Client Support**:
  - **Native Android 2FA App (`port 5901`, `v0.5.0`)**:
    - **Security & Persistence**: TLS 1.3 strict pinning, Ed25519 hardware-wrapped device key, **Dual Verification** (**1. Single-Use 8-char Session Code** → **2. 6-digit TOTP 2FA**), QR scan via camera or gallery, custom adaptive app icon, IPv4-first DNS resolution, and bulletproof profile persistence (`SharedPreferences.commit()` + atomic `fsync` JSON backup).
    - **Low-Latency Streaming**: Persistent Win32 GDI `mem_dc` + `CreateDIBSection` (with auto self-heal), **dirty-region delta JPEG tile (`0x03`) + 4:2:0 chroma + RGB_565 zero-copy `Canvas`**, **5-byte binary pointer (`0x04`)** with latest-only coalescing, 20ms burst capture, guaranteed 2s keepalive heartbeat, and live quality/resolution picker (`Hemat 40%`, `Seimbang 60%`, `Tajam 80%`, `Asli 100%`).
    - **Controls & Ergonomics**: Portrait dedicated trackpad + spaced animated 3D **Virtual Scroll Wheel** (with haptic tick + free Mixkit SFX), dedicated `Klik Kiri` / `Klik Kanan` buttons, **Maximize → Auto-Landscape** + **Pinch-to-Zoom (`1x–4x`)** + 2-finger pan + reset, **Live Keyboard Typing** (direct keystroke input), **Lucide vector icon-only toolbar**, and Landscape immersive fullscreen with floating `☰ Panel` side overlay.
    - **Audio, Webcam & Push-to-Talk (`v0.9.0`–`v0.9.2`)**:
      - **Laptop System Audio → Android** (`0x05`, WASAPI Loopback 16kHz mono PCM16, default muted, toggle via `VolumeX`/`Volume2`).
      - **Laptop Webcam → Android** (`0x06`, Media Foundation `RGB32`→`RGB24` fallback, RAM-only JPEG preview, zero disk recording).
      - **Android Mic → Laptop Speaker Push-to-Talk** (`0x07`, Win32 `waveOut` 16kHz mono PCM16) with **450ms Anti-Echo Half-Duplex Gate** suppressing WASAPI loopback while talking.
    - **Clipboard, Files & Background**: Seamless bidirectional clipboard sync (Laptop ↔ Android), upload/download file transfer (up to 50 MB), and persistent `ForegroundService` (stays connected when switching apps + ongoing push notification with **`Putus`** action).
  - **Play Store AVNC (`port 5900`)**: Standard RFB 3.8 + `VeNCrypt X509Vnc` (TLS 1.3 only), accepts 6-digit TOTP 2FA or single-use 8-char Session Code.
- **Windows LocalSystem Service & Lock Screen / UAC Capture (`v0.8.0`–`v0.8.1`)**:
  - Run `rust-remote-desktop-cli service install` (triggers native UAC elevation prompt automatically) to run as `LocalSystem` with a Session-1 interactive worker (`WTSGetActiveConsoleSessionId` + `CreateProcessAsUserW`).
  - Automatically migrates DPAPI state to machine-scoped `%PROGRAMDATA%\RustRemoteDesktop\state.dpapi` (locked down via `icacls`) and switches active desktop (`OpenInputDesktop`/`SetThreadDesktop`: `Default` ↔ `Winlogon`) so Windows Lock Screen PIN & UAC prompts stream live without blanking.
- **6 Independent Zero-Account Public Tunnel Networks (`--tunnel`, 11 Rolling Endpoints)**:
  - Automatic cascade when behind ISP CGNAT / Symmetric NAT (no port-forwarding, no account, no phone VPN required):
    1. `a.pinggy.io:443` (Pinggy TCP — fastest raw TCP)
    2. `ap.free.pinggy.io:443` (Pinggy Asia-Pacific TCP)
    3. `cloudflare` (`*.trycloudflare.com:443` WSS, via `cloudflared`)
    4. `serveo.net` (`*.serveousercontent.com:443` WSS)
    5. `localtunnel` (`*.loca.lt:443` WSS, pure Rust)
    6. `tunnl.gg` (`*.tunnl.gg:443` WSS)
    7. `localhost.run` (`*.lhr.life:443` WSS)
    8. `free.pinggy.io:443` (Pinggy Global TCP)
    9. `eu.free.pinggy.io:443` (Pinggy Europe TCP)
    10. `us.free.pinggy.io:443` (Pinggy US TCP)
    11. `bore.pub:7835` (native pure-Rust TCP)
  - Loopback-only RFC 6455 WebSocket auto-detect on port `5901` lets HTTPS/WSS tunnels (`port 443`) carry the exact same TLS 1.3 + SHA-256 pinned stream end-to-end — relay servers cannot decrypt or MITM traffic.
  - **One-Time Enrollment + E2E Auto-Discovery**: Host and Android exchange a random 256-bit `AES-256-GCM` rendezvous key + unguessable topic (`https://ntfy.sh` by default, configurable). Every `start --tunnel` publishes the latest `host:port` encrypted end-to-end; Android updates automatically on connect (with manual **`Edit`** fallback).
- **Terminal Unicode QR & Zero-Dep PNG QR (`--qr-png` / `qr_png_path`)**:
  - `init2fa` and `start --tunnel --enroll` print scannable Unicode QR codes directly in the terminal (when not using `--json`) and can also export crisp `.png` files via CLI or MCP.
- **Per-Monitor V2 DPI Awareness**: Captures full 125%/150% scaled Windows displays without cropping.

---

## Security Architecture

| Layer | Implementation |
| :--- | :--- |
| **Transport** | Strict **TLS 1.3 only** (`rustls`), no TLS 1.2 downgrade, no plaintext fallback. Persistent ECDSA P-256 X.509 cert with constant-time SHA-256 pinning (`MessageDigest.isEqual`). |
| **Host Secret Storage** | **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`) in `%APPDATA%\RustRemoteDesktop\state.dpapi` (or machine-scoped `%PROGRAMDATA%\RustRemoteDesktop\state.dpapi` in Service mode). Strict DPAPI-only load. |
| **Android Key Storage** | **Ed25519** device private key wrapped with **Android Keystore AES-256-GCM** (hardware-backed TEE/StrongBox). |
| **Authentication** | Domain-separated Ed25519 bound signature (`RUST-REMOTE-AUTH-V2\|<nonce>\|<tls_fp>\|<totp>\|<session_code>`) + **Dual Verification** (**Single-Use Auto-Rotating 8-char Session Code** + **6-digit TOTP 2FA**) with **monotonic DPAPI anti-replay** across restarts. Session Code auto-rotates immediately upon claim (`AUTH SUCCESS`) AND on disconnect (`Drop` guard). Reusing a consumed TOTP returns a clear *"wait for next 30s code"* prompt without rate-limit penalty. |
| **Anti-Spyware Media Lock (4-Layer)** | 1) **Host DPAPI Default OFF**: `allow_camera = false`, `allow_talkback = false` (tunable **only** from Host CLI/MCP, never from Android). 2) **Step-Up 2FA TOTP**: Enabling Camera or Mic PTT requires a fresh 6-digit TOTP signed with Ed25519 (`RUST-REMOTE-STEPUP-V1\|<nonce>\|<tls_fp>\|<feature>\|<totp>`) + anti-replay. 3) **Anti-Silent-Spying**: Audible laptop chime (`MessageBeep`), physical webcam LED, audit log, 5-min idle auto-off + disconnect auto-off. 4) **Zero Recording**: Media streams live over TLS 1.3 and are discarded from RAM immediately. |
| **Enrollment** | Single-use 5-minute token (constant-time compare, auto-revoked after 5 failed attempts across any IP) + Ed25519 **Proof-of-Possession** (`RUST-REMOTE-ENROLL-V1\|...`) + 2FA TOTP. |
| **Runtime Protection** | Single active session lock, configurable per-IP brute-force ban (default **5 fails → 10 min ban**, tunable via CLI `config`/flags & MCP `configure_security`, bounded map), live device revocation check every 5s, 15m session inactivity disconnect, 30m idle server shutdown, fail-safe `Drop` release of all held keys/mouse buttons, and Android `FLAG_SECURE` anti-screenshot. |

---

## Quick Start (CLI)

### 1. First-Time 2FA Setup (Once per Laptop)
```powershell
# Prints scannable Unicode QR directly in terminal + saves qr_2fa.png
.\target\release\rust-remote-desktop-cli.exe init2fa --qr-png qr_2fa.png
```
Scan with **Google Authenticator**, **Aegis**, or **1Password**.

### 2. Start Host (LAN or 5G Public Tunnel + 5-Min Android Enrollment)
```powershell
# LAN only (same Wi-Fi):
.\target\release\rust-remote-desktop-cli.exe start --enroll --qr-png qr_enroll.png

# 5G / Internet (automatic rolling across 6 networks / 11 endpoints + terminal QR):
.\target\release\rust-remote-desktop-cli.exe start --tunnel --enroll

# Force specific tunnel provider (auto | pinggy | cloudflare | serveo | localtunnel | tunnl_gg | localhost_run | bore):
.\target\release\rust-remote-desktop-cli.exe start --tunnel --tunnel-provider cloudflare --enroll --json
```

### 3. Manage Devices, Rate-Limits & Camera / Talkback Permissions
```powershell
.\target\release\rust-remote-desktop-cli.exe devices list
.\target\release\rust-remote-desktop-cli.exe devices revoke <device_id>

# View current security policy (rate-limit + camera/talkback flags):
.\target\release\rust-remote-desktop-cli.exe config

# Update rate-limit & enable/disable Laptop Webcam or Mic Push-to-Talk (default OFF):
.\target\release\rust-remote-desktop-cli.exe config --max-auth-failures 5 --ban-minutes 10 --allow-camera true --allow-talkback true --json

# Or override rate-limit per-session on startup:
.\target\release\rust-remote-desktop-cli.exe start --tunnel --max-auth-failures 7 --ban-minutes 5
```

### 4. Optional: Windows LocalSystem Service (Lock Screen PIN & UAC Capture)
```powershell
# Triggers UAC Administrator prompt automatically, installs service & migrates DPAPI state:
.\target\release\rust-remote-desktop-cli.exe service install

# Manage service:
.\target\release\rust-remote-desktop-cli.exe service status
.\target\release\rust-remote-desktop-cli.exe service start
.\target\release\rust-remote-desktop-cli.exe service stop
.\target\release\rust-remote-desktop-cli.exe service uninstall
```

---

## Platform Support & Installation

> [!NOTE]
> **Testing Status**: End-to-end testing has only been performed on **Windows 10/11 (x64)** with the **Android** client. The **Linux (X11/Wayland)** and **macOS** host backends are implemented in source code, but **have not been tested on real Linux or macOS machines yet** — expect rough edges and please report issues if you try them.

| Platform | Status | Capture / Input Backend | Secret Storage |
| :--- | :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | **Supported (Tested)** | Persistent Win32 GDI `BitBlt` (DPI V2 + `Winlogon` Service) + `SendInput` + WASAPI/MF/`waveOut` | Windows DPAPI (`state.dpapi`) |
| **Ubuntu / Linux (X11)** | **Implemented (Untested)** | ImageMagick `import` (PPM P6) + `xdotool` | `~/.config/rust-remote-desktop/state.json` (`0600`) |
| **Ubuntu / Linux (Wayland)** | **Implemented (Untested)** | `grim` (PPM P6) + `ydotool` / `wtype` | `~/.config/rust-remote-desktop/state.json` (`0600`) |
| **macOS (Apple Silicon / Intel)** | **Implemented (Untested)** | Built-in `screencapture` (BMP) + **CoreGraphics** FFI (`CGEventPost`) | `~/Library/Application Support/RustRemoteDesktop/state.json` (`0600`) |
| **Android 8+ (`arm64-v8a`)** | **Supported (Tested)** | Native Kotlin Compose (`~8.8 MB` APK) + Play Store **AVNC** | Android Keystore AES-256-GCM |

### Windows 10 / 11
1. Install **Rust (MSVC toolchain)** via [rustup.rs](https://rustup.rs) + **Visual Studio Build Tools (Desktop development with C++)**.
2. Ensure **Windows OpenSSH Client** is installed (built into Windows 10/11).
3. Build:
   ```powershell
   git clone -b development https://github.com/eqqi33/rust-remote-cli-mcp.git
   cd rust-remote-cli-mcp
   cargo test --release
   cargo build --release
   ```
4. *(Optional LAN)* Allow TCP `5900` & `5901` on Private networks in Windows Firewall (not needed with `--tunnel`).

### Ubuntu / Debian Linux (X11 & Wayland) — *Untested*
1. Install Rust + system capture/input tools:
   ```bash
   # Rust toolchain + OpenSSH
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   sudo apt update && sudo apt install -y build-essential openssh-client

   # For X11 sessions:
   sudo apt install -y imagemagick xdotool

   # For Wayland sessions (wlroots / Sway / Hyprland):
   sudo apt install -y grim ydotool wtype
   ```
2. Build & run:
   ```bash
   git clone -b development https://github.com/eqqi33/rust-remote-cli-mcp.git
   cd rust-remote-cli-mcp
   cargo test --release && cargo build --release
   ./target/release/rust-remote-desktop-cli init2fa --qr-png qr_2fa.png
   ./target/release/rust-remote-desktop-cli start --tunnel --enroll --qr-png qr_enroll.png
   ```

### macOS (Apple Silicon & Intel) — *Untested*
1. Install Xcode Command Line Tools & Rust:
   ```bash
   xcode-select --install
   curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
   ```
2. Build & run:
   ```bash
   git clone -b development https://github.com/eqqi33/rust-remote-cli-mcp.git
   cd rust-remote-cli-mcp
   cargo test --release && cargo build --release
   ./target/release/rust-remote-desktop-cli init2fa --qr-png qr_2fa.png
   ./target/release/rust-remote-desktop-cli start --tunnel --enroll --qr-png qr_enroll.png
   ```
3. Grant **Screen Recording** and **Accessibility** permissions to your Terminal / `rust-remote-desktop-cli` in **System Settings → Privacy & Security**.

### Android Client Install (Universal Across Windows, Linux & macOS Hosts)
- Build or copy `dist/RustRemoteDesktop-0.5.0.apk` (`~8.8 MB`, `arm64-v8a`) to your phone and install, **or** install **AVNC** (*Gaurav Ujjwal*) directly from Google Play Store.
- The exact same Android APK connects seamlessly to **Windows**, **Ubuntu/Linux (X11 & Wayland)**, and **macOS** hosts without rebuilding or reinstalling — the TLS 1.3 + Ed25519 + 2FA TOTP wire protocol is identical on all OSes. Supports both **Camera QR scan** and **Gallery image QR scan**.

---

## MCP Server (`rust-remote-desktop-cli mcp`)

Uses standard **Model Context Protocol (`2024-11-05`) JSON-RPC 2.0 over stdio** — compatible with **Antigravity**, **Claude Desktop**, **Claude Code**, **Cursor**, **Windsurf**, **Cline**, and any MCP stdio client.

### Antigravity / Windsurf (`mcp_config.json`) & Claude Desktop (`claude_desktop_config.json`)
```json
{
  "mcpServers": {
    "rust-remote-desktop": {
      "command": "C:\\Users\\<YOU>\\Projects\\Playground\\Windows\\rust-remote-desktop-cli\\target\\release\\rust-remote-desktop-cli.exe",
      "args": ["mcp"]
    }
  }
}
```

### Cursor (`.cursor/mcp.json`)
Same `mcpServers` JSON block as above.

### Claude Code CLI
```powershell
claude mcp add rust-remote-desktop -- "C:\path\to\rust-remote-desktop-cli.exe" mcp
```

### Linux / macOS MCP Command Example
```json
{
  "mcpServers": {
    "rust-remote-desktop": {
      "command": "/path/to/rust-remote-desktop-cli/target/release/rust-remote-desktop-cli",
      "args": ["mcp"]
    }
  }
}
```

### Exposed MCP Tools (9)

| Tool | Description |
| :--- | :--- |
| `init_2fa` | Initialize/show DPAPI-encrypted TOTP secret, `otpauth://` URI, and optional `qr_png_path`. |
| `start_remote_session` | Start VNC/AVNC (`5900`) + Native Android 2FA (`5901`), optional `tunnel: true`, `tunnel_provider`, `open_enrollment: true`, `qr_png_path`, `max_auth_failures`, `ban_minutes`. |
| `create_enrollment_qr` | Generate single-use 5-minute Android enrollment token, `qr_json`, and optional `qr_png_path`. |
| `list_trusted_devices` | List all enrolled Android devices. |
| `revoke_trusted_device` | Revoke an enrolled Android device by `device_id` (forcibly disconnects active session within <=5s). |
| `configure_security` | View or update persisted rate-limit settings (`max_auth_failures` 1..=50, `ban_minutes` 1..=1440) and host-side media permissions (`allow_camera`, `allow_talkback`); applies live to any active session. |
| `get_remote_status` | Return active status, LAN/public tunnel address, single-use Session Code, TLS fingerprint, security policy, connected count, and audit logs. |
| `rotate_otp` | Rotate active 8-char Session Code without restarting the server. |
| `stop_remote_session` | Stop the server, close all sockets, and tear down any active tunnel. |

---

## Design & Architecture Blueprint

- **FigCraft UI/UX File**: [`design/Rust_Remote_Desktop_2FA.figcraft`](design/Rust_Remote_Desktop_2FA.figcraft) — 4 pages covering Portrait/Landscape Android `v0.5.0` screens (Trackpad + Virtual Scroll Wheel, Maximize/Zoom, Audio/Camera/PTT, Step-Up 2FA & Camera Preview modals) and Rust Host `v0.9.2` CLI/MCP/Security architecture.

---

## Build from Source

### Rust Host (Windows MSVC)
```powershell
cargo test --release
cargo build --release
```
Output: `target\release\rust-remote-desktop-cli.exe`

### Android Client (Kotlin Compose, `arm64-v8a` R8 Release)
```powershell
cd android
gradle testDebugUnitTest jacocoTestReport
gradle assembleRelease
```
Output: `android\app\build\outputs\apk\release\app-release.apk`

---

## Open Source, Contributing & License

`rust-remote-desktop-cli` and its Android 2FA client are **open source** and released under the **[MIT License](LICENSE)** — free to use, modify, audit, and distribute.

- **Contributing**: See [CONTRIBUTING.md](CONTRIBUTING.md) for Clean Architecture module layout, unit test & coverage commands (LLVM + JaCoCo), and PR guidelines. Test reports from real **Linux (X11/Wayland)** and **macOS** machines are especially helpful.
- **Security Reports**: See [SECURITY.md](SECURITY.md) for private vulnerability disclosure.
- **License**: [MIT License](LICENSE) © 2026 `eqqi33`.
