use std::fs;
use std::path::{Path, PathBuf};

const CACHE_SCHEMA_VERSION: &str = "v1";

fn collect_cpp_files(dir: &Path, exclude: &[&str]) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.extension().and_then(|s| s.to_str()) == Some("cpp")
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|name| !exclude.contains(&name))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    Ok(files)
}

fn configure_common(build: &mut cc::Build, pluto_src: &Path, soup_root: &Path, cpp_dir: &Path) {
    build
        .cpp(true)
        .include(pluto_src)
        .include(soup_root)
        .include(cpp_dir)
        .define("_CRT_SECURE_NO_WARNINGS", None)
        .define("PLUTO_NO_FILESYSTEM", None)
        .define("PLUTO_NO_OS_EXECUTE", None)
        .define("PLUTO_NO_BINARIES", None)
        .define("PLUTO_DISABLE_HTTP_COMPLETELY", None)
        .define("PLUTO_DISABLE_COMPILED", None)
        .define(
            "PLUTO_DONT_LOAD_ANY_STANDARD_LIBRARY_CODE_WRITTEN_IN_PLUTO",
            None,
        )
        .warnings(false);

    if cfg!(target_env = "msvc") {
        build
            .flag("/std:c++20")
            .flag("/EHsc")
            .flag("/utf-8")
            .flag("/W0");
    } else {
        build.flag("-std=c++20");
    }
}

fn static_lib_filename(name: &str) -> String {
    if cfg!(target_env = "msvc") {
        format!("{name}.lib")
    } else {
        format!("lib{name}.a")
    }
}

fn resolve_cache_dir(manifest_dir: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let target_dir = match std::env::var("CARGO_TARGET_DIR") {
        Ok(dir) if !dir.trim().is_empty() => PathBuf::from(dir),
        _ => manifest_dir.join("../../target"),
    };
    let target = std::env::var("TARGET")?;
    let opt_level = std::env::var("OPT_LEVEL")?;
    let debug = std::env::var("DEBUG")?;
    let key = format!("{target}-opt{opt_level}-debug{debug}-{CACHE_SCHEMA_VERSION}");
    Ok(target_dir.join("pluto-static-cache").join(key))
}

fn compile_or_load_cached(
    lib_name: &str,
    files: &[PathBuf],
    pluto_src: &Path,
    soup_root: &Path,
    cpp_dir: &Path,
    cache_dir: &Path,
    force_rebuild: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let filename = static_lib_filename(lib_name);
    let cached_path = cache_dir.join(&filename);
    if !force_rebuild
        && cached_path
            .metadata()
            .map(|m| m.is_file() && m.len() > 0)
            .unwrap_or(false)
    {
        println!("cargo:rustc-link-search=native={}", cache_dir.display());
        println!("cargo:rustc-link-lib=static={lib_name}");
        return Ok(());
    }

    let mut build = cc::Build::new();
    configure_common(&mut build, pluto_src, soup_root, cpp_dir);
    build.files(files);
    build.compile(lib_name);

    // Persist freshly compiled archive into workspace cache for instant subsequent rebuilds.
    let out_dir = PathBuf::from(std::env::var("OUT_DIR")?);
    let built_path = out_dir.join(&filename);
    if built_path.is_file() {
        fs::create_dir_all(cache_dir)?;
        let tmp_path = cache_dir.join(format!("{filename}.tmp"));
        fs::copy(&built_path, &tmp_path)?;
        let _ = fs::remove_file(&cached_path);
        fs::rename(&tmp_path, &cached_path)?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let pluto_root = manifest_dir.join("../../vendor/pluto");
    let pluto_src = pluto_root.join("src");
    let soup_root = pluto_src.join("vendor/Soup");
    let soup_src = soup_root.join("soup");
    let cpp_dir = manifest_dir.join("cpp");
    let cache_dir = resolve_cache_dir(&manifest_dir)?;
    let force_rebuild = std::env::var("LLT_PLUTO_REBUILD")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false);

    println!("cargo:rerun-if-changed=cpp/pluto_bridge.h");
    println!("cargo:rerun-if-changed=cpp/pluto_bridge.cpp");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=LLT_PLUTO_REBUILD");

    // 1. Soup static library (113 files) — cached per target/profile
    let soup_files = collect_cpp_files(&soup_src, &[])?;
    compile_or_load_cached(
        "pluto_soup",
        &soup_files,
        &pluto_src,
        &soup_root,
        &cpp_dir,
        &cache_dir,
        force_rebuild,
    )?;

    // 2. Pluto core static library (51 files; exclude CLI executables lua.cpp & luac.cpp)
    let pluto_files = collect_cpp_files(&pluto_src, &["lua.cpp", "luac.cpp"])?;
    compile_or_load_cached(
        "pluto_core",
        &pluto_files,
        &pluto_src,
        &soup_root,
        &cpp_dir,
        &cache_dir,
        force_rebuild,
    )?;

    // 3. Compile our thin C++ exception-safe FFI bridge separately for fast rebuilds
    let mut bridge_build = cc::Build::new();
    configure_common(&mut bridge_build, &pluto_src, &soup_root, &cpp_dir);
    bridge_build.file(cpp_dir.join("pluto_bridge.cpp"));
    bridge_build.compile("pluto_bridge");

    if cfg!(target_os = "windows") {
        for lib in [
            "ws2_32", "bcrypt", "dnsapi", "advapi32", "user32", "shell32", "crypt32", "iphlpapi",
            "ole32",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
    Ok(())
}
