# Contributing to rust-remote-desktop-cli

This project is open source under the [MIT License](LICENSE). Bug reports, platform test reports (especially **Linux X11/Wayland** and **macOS**), documentation fixes, and pull requests are welcome.

## Repository Layout

- `src/domain/` — Security primitives (`security.rs`), TOTP (`totp.rs`), and DPAPI/JSON state (`registry.rs`).
- `src/application/` — Session lifecycle orchestration (`server.rs`).
- `src/protocol/` — Native Android wire protocol (`android/{transport,auth,video,files,media_session,session}.rs`) and RFB/VNC (`rfb.rs`, `vnc_des.rs`).
- `src/infra/` — OS backends (`platform/{capture,input,media,clipboard,service}.rs`) and networking (`network/{rendezvous.rs,tunnel/}`).
- `src/adapters/` — CLI (`cli.rs`) and MCP stdio server (`mcp.rs`).
- `android/` — Kotlin Jetpack Compose client organized into `domain/model/`, `data/{network,media,device}/`, `ui/{theme,components,screens}/`, and root Android entry points (`MainActivity.kt`, `RemoteSessionService.kt`).

## Running Tests & Coverage

### Rust Host

```powershell
cargo test
cargo build --release
```

Coverage with LLVM (`rustup component add llvm-tools-preview`):

```powershell
$env:RUSTFLAGS = "-C instrument-coverage"
$env:LLVM_PROFILE_FILE = "target/coverage/rust-%p-%m.profraw"
cargo test --target-dir target/cov-build
llvm-profdata merge -sparse target/coverage/*.profraw -o target/coverage/merged.profdata
llvm-cov report --ignore-filename-regex='(\.cargo|rustc|registry\\src)' --instr-profile=target/coverage/merged.profdata <test-binary>
```

### Android Client

```powershell
cd android
gradle testDebugUnitTest jacocoTestReport
gradle assembleRelease
```

JaCoCo HTML report output: `android/app/build/reports/jacoco/jacocoTestReport/html/index.html`.

## Pull Request Guidelines

1. Branch from `development` and keep changes focused on one issue or feature.
2. Preserve wire-protocol compatibility, TLS 1.3 strict pinning, and host-side default-OFF camera/talkback locks.
3. Run `cargo test` (and `gradle testDebugUnitTest` for Android changes) before opening a PR.
4. For Linux or macOS PRs, mention the OS version and display server (`X11`, `Wayland`, or `macOS`) you tested on.
