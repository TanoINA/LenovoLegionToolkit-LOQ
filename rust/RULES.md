# Rust Port Engineering Rules (Lenovo Legion Toolkit - LOQ)

These rules govern every crate under `rust/`. Violations fail the wave gate.

## 1. Safety & Win32 ABI Invariants
- Never manually guess `cbSize` or struct byte offsets for Win32 APIs (`SetupDi*`, `NOTIFYICONDATAW`, `BATTERY_*`, `DISPLAYCONFIG_*`, `SP_DEVICE_INTERFACE_DETAIL_DATA_W`, etc.). Always use `std::mem::size_of::<T>() as u32` (or exact `windows` crate struct sizes) AND add a unit test asserting `std::mem::size_of::<T>()` matches the documented Windows x64 ABI size.
- Minimize and isolate `unsafe` inside dedicated modules (`ffi`, `win32`, `ioctl`, `pluto_sys`). Every `unsafe` block MUST have a `// SAFETY:` comment explaining the exact invariant upheld.
- Never allow a C++ exception (from `PlutoLang/Pluto`) to unwind across `extern "C"` into Rust, and never allow a Rust panic to unwind into C++ or Win32 callbacks (`std::panic::catch_unwind`).

## 2. Error Handling & Panics
- Never use `.unwrap()`, `.expect()`, `panic!()`, `todo!()`, or `unimplemented!()` in library or runtime code on fallible paths. Return typed `Result<T, E>` (via `thiserror` in libraries, `anyhow` in binaries).
- Log and handle errors cleanly on background threads and UI callbacks; never silently swallow hardware/IO failures with empty catch blocks.

## 3. Code Quality Gate (Every Wave)
Every wave must pass all of the following before checkpointing:
1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace`
4. Zero regressions in JSON schema golden tests (exact compatibility with C# `v2.38.0.0-loq` `%LOCALAPPDATA%\LenovoLegionToolkit\*.json`) and Named Pipe wire-protocol tests.

## 4. Compatibility & Isolation
- The original C#/.NET 9 codebase at repo root stays untouched as the live reference until final cutover (Wave 5).
- All Rust work lives under `rust/`.
- No emojis in code, comments, commit messages, or markdown docs.
- Git author: `Tano <90976970+TanoINA@users.noreply.github.com>`.
