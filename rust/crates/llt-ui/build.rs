use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=../../../LenovoLegionToolkit.WPF/Assets/icon.ico");

    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    slint_build::compile_with_config("ui/app.slint", config)?;

    #[cfg(target_os = "windows")]
    embed_windows_resources()?;

    Ok(())
}

#[cfg(target_os = "windows")]
fn embed_windows_resources() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR")?);
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let icon_path = manifest_dir
        .join("../../../LenovoLegionToolkit.WPF/Assets/icon.ico")
        .canonicalize()?;

    let manifest_src = std::fs::read_to_string(manifest_dir.join("app.manifest"))?;
    let effective_manifest = if profile == "release" {
        manifest_src
    } else {
        // Keep PerMonitorV2 DPI awareness in Debug/test harnesses without blocking `cargo test` with UAC (os error 740).
        manifest_src.replace(r#"level="requireAdministrator""#, r#"level="asInvoker""#)
    };
    let manifest_out = out_dir.join("effective.manifest");
    std::fs::write(&manifest_out, effective_manifest)?;

    let rc_path = out_dir.join("llt_ui.rc");
    let res_path = out_dir.join("llt_ui.res");

    let icon_str = escape_rc_path(&icon_path);
    let manifest_str = escape_rc_path(&manifest_out);

    let rc_content = format!(
        r#"1 ICON "{icon_str}"
1 24 "{manifest_str}"

1 VERSIONINFO
FILEVERSION 2,38,0,0
PRODUCTVERSION 2,38,0,0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Tano / LenovoLegionToolkit-Team"
            VALUE "FileDescription", "Lenovo Legion Toolkit (LOQ Rust + Pluto Edition)"
            VALUE "FileVersion", "2.38.0.0"
            VALUE "InternalName", "Lenovo Legion Toolkit"
            VALUE "OriginalFilename", "Lenovo Legion Toolkit.exe"
            VALUE "ProductName", "Lenovo Legion Toolkit"
            VALUE "ProductVersion", "2.38.0.0-loq-rust"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    );
    std::fs::write(&rc_path, rc_content)?;

    if let Some(rc_exe) = find_rc_exe() {
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status()?;
        if !status.success() {
            return Err(format!("rc.exe failed with status {status}").into());
        }
        // Only link UAC manifest + icon into the GUI binary, not `cargo test` harnesses.
        println!(
            "cargo:rustc-link-arg-bin=lenovo-legion-toolkit={}",
            res_path.display()
        );
    } else {
        println!(
            "cargo:warning=rc.exe not found in Windows Kits; skipping UAC manifest & icon embed"
        );
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn escape_rc_path(path: &Path) -> String {
    let raw = path.display().to_string();
    let stripped = raw.strip_prefix(r"\\?\").unwrap_or(&raw);
    stripped.replace('\\', "\\\\")
}

#[cfg(target_os = "windows")]
fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(status) = Command::new("rc.exe").arg("/?").output()
        && status.status.code().is_some()
    {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(kits_bin)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path().join("x64").join("rc.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}
