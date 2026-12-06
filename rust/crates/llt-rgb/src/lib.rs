pub mod four_zone;
pub mod hid;
pub mod lamp_array;
pub mod spectrum;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RgbError {
    #[error("RGB device not supported or not found: {0}")]
    Unsupported(String),
    #[error("invalid RGB/Spectrum parameter: {0}")]
    InvalidInput(String),
    #[error("HID/Win32 error in {op}: {message}")]
    Hid { op: &'static str, message: String },
    #[error("hardware error: {0}")]
    Hw(#[from] llt_hw::HwError),
}
