use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=../llt-ui/app.manifest");
    println!("cargo:rerun-if-changed=../../../LenovoLegionToolkit.WPF/Assets/icon.ico");

    #[cfg(target_os = "windows")]
    {
        let out_dir = PathBuf::from(std::env::var("OUT_DIR")?);
        let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
        let profile = std::env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
        let icon_path = manifest_dir
            .join("../../../LenovoLegionToolkit.WPF/Assets/icon.ico")
            .canonicalize()?;
        let manifest_src = std::fs::read_to_string(manifest_dir.join("../llt-ui/app.manifest"))?;
        let effective_manifest = if profile == "release" {
            manifest_src
        } else {
            manifest_src.replace(r#"level="requireAdministrator""#, r#"level="asInvoker""#)
        };
        let manifest_out = out_dir.join("effective.manifest");
        std::fs::write(&manifest_out, effective_manifest)?;

        let rc_path = out_dir.join("llt_probe.rc");
        let res_path = out_dir.join("llt_probe.res");
        let icon_str = escape_rc_path(&icon_path);
        let manifest_str = escape_rc_path(&manifest_out);
        std::fs::write(
            &rc_path,
            format!("1 ICON \"{icon_str}\"\n1 24 \"{manifest_str}\"\n"),
        )?;
        if let Some(rc_exe) = find_rc_exe() {
            let status = Command::new(&rc_exe)
                .arg("/nologo")
                .arg("/fo")
                .arg(&res_path)
                .arg(&rc_path)
                .status()?;
            if status.success() {
                println!("cargo:rustc-link-arg-bin=llt-probe={}", res_path.display());
            }
        }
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
