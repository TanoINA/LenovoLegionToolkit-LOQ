pub mod audio;
pub mod autorun;
pub mod battery;
pub mod compatibility;
pub mod dgpu;
pub mod display;
pub mod drivers;
pub mod features;
pub mod god_mode;
pub mod ipc_bridge;
pub mod lenovo_wmi;
pub mod power;
pub mod smart_fn_lock;
pub mod wifi;
pub mod wmi;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum HwError {
    #[error("feature or device is not supported: {0}")]
    Unsupported(String),
    #[error("invalid argument or state: {0}")]
    InvalidInput(String),
    #[error("Win32 API error in {op}: {message}")]
    Win32 { op: &'static str, message: String },
    #[error("WMI error in {op}: {message}")]
    Wmi { op: &'static str, message: String },
    #[error("IOCTL error on {device}: {message}")]
    Ioctl {
        device: &'static str,
        message: String,
    },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
