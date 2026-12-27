# Noir

A minimal black-and-white desktop browser written in Rust and powered by Servo.

## Build locally

Install the stable Rust toolchain and the native libraries required by Servo for your operating system, then run:

```sh
cargo build --release
```

The GitHub Actions workflow builds Debian Linux and Windows targets when run manually from the repository’s Actions tab. The run publishes build artifacts named `Noir-Debian` and `Noir-Windows`.

## Project files

- `src/main.rs` — desktop window, Servo integration, tabs, and input handling
- `src/ui.html` — Noir’s black-and-white browser interface
- `Cargo.toml` — Rust package and dependencies
- `.github/workflows/build.yml` — manual Linux and Windows build workflow
