# Research: Embedding PlutoLang/Pluto 0.13.3 in Rust (MSVC Static)

## Pin & Source Layout
- Repository: `https://github.com/PlutoLang/Pluto`
- Pinned release tag: `0.13.3` (commit `2d6e5b939f3b02268b676e0d9fbb0f57b4ca9fff`)
- Vendored location: `rust/vendor/pluto/` (`.git` and `testes/` stripped to keep repo lean)
- License: MIT (compatible with GPLv3 host repository)

## Build Architecture (MSVC x64)
- Language standard: C++20 (`/std:c++20`, `/EHsc`, `/D_CRT_SECURE_NO_WARNINGS`)
- Pluto core sources: all 51 `src/*.cpp` excluding `lua.cpp` and `luac.cpp`
- Bundled Soup sources: all 113 `src/vendor/Soup/soup/*.cpp`
- Include dirs: `rust/vendor/pluto/src` and `rust/vendor/pluto/src/vendor/Soup`
- Windows link libraries: `ws2_32`, `bcrypt`, `dnsapi`, `advapi32`, `user32`, `shell32`, `crypt32`

## Critical FFI Safety Invariant: C++ Exception Boundary
Pluto is compiled as C++ and uses C++ exceptions inside `luaD_throw` (not C `longjmp`).
Calling raw `lua_*` functions directly from Rust across `extern "C"` would cause UB/abort if any Lua API call throws an error.

Therefore `llt-pluto` MUST NOT expose raw `lua_*` functions to Rust directly. Instead, `crates/llt-pluto/cpp/pluto_bridge.cpp` provides a narrow `extern "C"` boundary where:
1. Every entrypoint wraps Pluto/Lua calls inside `try { ... } catch (...)` and/or `lua_pcall`.
2. Host callbacks from Pluto into Rust return a status code + error message buffer, and the C++ shim converts errors via `luaL_error` on the C++ side only after Rust has returned cleanly.
3. No C++ exception ever crosses the `extern "C"` ABI boundary into Rust, and no Rust panic ever unwinds into C++ (`std::panic::catch_unwind` around all Rust host callbacks).

## Defense-in-Depth Sandbox Design
Compiled into the static library via `build.rs` defines:
- `PLUTO_NO_FILESYSTEM` (disables `io`, `os.remove`, `os.rename`, `$include`)
- `PLUTO_NO_OS_EXECUTE` (disables `os.execute`, `io.popen`)
- `PLUTO_NO_BINARIES` (disables `package.loadlib`, `ffi.open`, native `require`)
- `PLUTO_DISABLE_HTTP_COMPLETELY` (forces HTTP calls to fail)
- `PLUTO_DISABLE_COMPILED` (blocks loading untrusted precompiled bytecode)
- `PLUTO_DONT_LOAD_ANY_STANDARD_LIBRARY_CODE_WRITTEN_IN_PLUTO` (avoids dependency on `debug.getinfo` during startup)

Verified MSVC / Pluto 0.13.3 compatibility notes:
- `cc-rs` passes `-Brepro` to MSVC, which shortens `__TIME__` to 1-2 bytes and triggers a `consteval` out-of-bounds read in `Soup/soup/rand.hpp`. Patched `getConstexprSeed()` with `if constexpr (sizeof(__TIME__) >= 9)` + deterministic fallback seed `0x504C5554u` to keep reproducible builds working cleanly.
- Upstream Pluto 0.13.3's `PLUTO_MEMORY_LIMIT` macro fails to compile against Lua 5.5's renamed `global_State` and `soup::memAllocator`. Instead, `pluto_bridge.cpp` enforces a 64 MB hard memory cap directly via a custom bounded `lua_Alloc` passed to `lua_newstate(bounded_lua_alloc, vm, luaL_makeseed(nullptr))`.
- Pluto built-in libraries (`json`, `crypto`, `assert`, etc.) are registered with `glb = 0` into the sandboxed `require()` registry (accessible via `require("pluto:<name>")` or `require("<name>")`) so they do not clobber Lua base globals such as `assert()`.
- Lua's `luaL_error` uses Lua's own formatter (`%s`, not `%.*s`); `pluto_bridge.cpp` converts `string_view` to NUL-terminated `std::string` before calling `luaL_error`.

Runtime library whitelist in `pluto_bridge.cpp`:
- Loaded: `base` (with `dofile`, `loadfile`, `load` removed or restricted), `coroutine`, `math`, `string`, `table`, `utf8`, `json`, `base32`, `base64`, `crypto`, `assert`, `vector3`, `url`, `regex`, `bigint`, `xml`, `buffer`.
- Restricted `os`: custom table exposing ONLY `clock`, `time`, `date`, `difftime`.
- Never loaded: `io`, `debug`, `package`, `http`, `socket`, `ffi`, `wasm`, `canvas`, `scheduler`.
- Runtime execution guard: `lua_sethook(..., LUA_MASKCOUNT, 10_000)` checking both instruction budget and wall-clock deadline (default 5 seconds, configurable per execution).

## Host API Surface (`llt` global table)
- `llt.log(msg)` — records script log line (captured in execution output + forwarded to host callback)
- `llt.print(...)` — overrides global `print` to capture output cleanly without touching stdout
- `llt.version()` — returns LLT version string
- `llt.get_feature(name)` — delegates to Rust `ScriptHost` trait
- `llt.set_feature(name, value)` — delegates to Rust `ScriptHost` trait
- `llt.run_action(name)` — delegates to Rust `ScriptHost` trait
- `llt.notify(title, body)` — delegates to Rust `ScriptHost` trait
- `llt.sleep(ms)` — bounded sleep (capped by remaining execution timeout)

## Plugin Format (`.pluto` replacing `.NET DLL` plugins)
- Directory: `%LOCALAPPDATA%\LenovoLegionToolkit\plugins\<plugin-id>\`
- Manifest: `plugin.json` (`id`, `name`, `version`, `author`, `description`, `entry`, `permissions`, `min_llt_version`)
- Entry script: `main.pluto` exporting optional lifecycle hooks `on_load()`, `on_unload()`, `on_event(event_name, payload)`
- Runs inside the same sandboxed `PlutoRuntime` with explicit permission checks declared in `plugin.json`.
