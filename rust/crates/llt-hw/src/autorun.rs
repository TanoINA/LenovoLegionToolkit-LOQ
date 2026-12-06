use std::path::Path;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::HwError;

/// Exact Windows Task Scheduler task name matching C# `Autorun.cs`.
pub const AUTORUN_TASK_NAME: &str =
    "LenovoLegionToolkit_Autorun_6efcc882-924c-4cbc-8fec-f45c25696f98";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutorunState {
    Disabled,
    Enabled,
    EnabledDelayed,
}

pub fn get_state() -> Result<AutorunState, HwError> {
    let output = Command::new("schtasks.exe")
        .args(["/Query", "/TN", AUTORUN_TASK_NAME, "/XML"])
        .output()?;

    if !output.status.success() {
        return Ok(AutorunState::Disabled);
    }

    let xml = decode_schtasks_output(&output.stdout);
    if xml.contains("<Delay>PT30S</Delay>") {
        Ok(AutorunState::EnabledDelayed)
    } else {
        Ok(AutorunState::Enabled)
    }
}

pub fn decode_schtasks_output(raw: &[u8]) -> String {
    if raw.len() >= 2 && raw[0] == 0xFF && raw[1] == 0xFE {
        let u16s: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if raw.len() >= 4 && raw[1] == 0 && raw[3] == 0 {
        let u16s: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    String::from_utf8_lossy(raw).into_owned()
}

pub fn set_state(state: AutorunState, exe_path: &Path) -> Result<(), HwError> {
    match state {
        AutorunState::Disabled => {
            let _ = Command::new("schtasks.exe")
                .args(["/Delete", "/TN", AUTORUN_TASK_NAME, "/F"])
                .output()?;
            Ok(())
        }
        AutorunState::Enabled | AutorunState::EnabledDelayed => {
            let delayed = state == AutorunState::EnabledDelayed;
            let xml = build_task_xml(exe_path, delayed);
            let temp_xml = std::env::temp_dir().join("llt_autorun_task.xml");
            std::fs::write(&temp_xml, xml.as_bytes())?;

            let output = Command::new("schtasks.exe")
                .args([
                    "/Create",
                    "/TN",
                    AUTORUN_TASK_NAME,
                    "/XML",
                    &temp_xml.to_string_lossy(),
                    "/F",
                ])
                .output()?;
            let _ = std::fs::remove_file(&temp_xml);

            if !output.status.success() {
                return Err(HwError::Win32 {
                    op: "schtasks /Create",
                    message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
                });
            }
            Ok(())
        }
    }
}

pub fn build_task_xml(exe_path: &Path, delayed: bool) -> String {
    let exe_str = escape_xml(&exe_path.to_string_lossy());
    let work_dir = exe_path
        .parent()
        .map(|p| escape_xml(&p.to_string_lossy()))
        .unwrap_or_default();
    let delay_tag = if delayed {
        "      <Delay>PT30S</Delay>\r\n"
    } else {
        ""
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n\
<Task version=\"1.4\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
{delay_tag}\
      <Enabled>true</Enabled>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>HighestAvailable</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Enabled>true</Enabled>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>rundll32.exe</Command>\r\n\
      <Arguments>shell32.dll,ShellExec_RunDLL &quot;{exe_str}&quot; --minimized</Arguments>\r\n\
      <WorkingDirectory>{work_dir}</WorkingDirectory>\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
