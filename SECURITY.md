# Security Policy

## Supported Versions

| Component | Version | Status |
| :--- | :--- | :--- |
| Rust Host (`rust-remote-desktop-cli`) | `0.9.x` | Supported |
| Android 2FA Client | `0.5.x` | Supported |

## Reporting a Vulnerability

Do **not** open a public GitHub issue for security vulnerabilities (authentication bypass, TLS pinning bypass, DPAPI/Keystore key leak, remote code execution, or unauthorized camera/microphone access).

Instead, report privately through **GitHub Security Advisories** (`Security` → `Report a vulnerability`) on [eqqi33/rust-remote-cli-mcp](https://github.com/eqqi33/rust-remote-cli-mcp/security).

Include:
- Affected component and version (Rust Host or Android APK)
- Steps to reproduce or proof-of-concept
- Expected vs. actual security behavior

## Security Guarantees Maintained by Design

- Strict **TLS 1.3 only** with constant-time SHA-256 certificate pinning.
- **Dual Verification** (single-use auto-rotating 8-char Session Code + 6-digit RFC 6238 TOTP with monotonic anti-replay) bound to an **Ed25519** device signature.
- **Host Default-OFF Media Lock**: `allow_camera` and `allow_talkback` default to `false` in DPAPI storage, can only be enabled locally on the host, require fresh Step-Up 2FA, trigger an audible chime + physical webcam LED, auto-shutoff after 5 minutes, and never record to disk.
