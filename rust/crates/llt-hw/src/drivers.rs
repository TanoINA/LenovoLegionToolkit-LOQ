use std::ffi::c_void;
use std::mem::{MaybeUninit, size_of};
use std::sync::Mutex;

use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_DATA, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::core::PCWSTR;

use crate::HwError;

pub const IOCTL_ENERGY_BATTERY_INFORMATION: u32 = 0x8310_2138;
pub const IOCTL_ENERGY_SETTINGS: u32 = 0x8310_20E8;
pub const IOCTL_ENERGY_BATTERY_CHARGE_MODE: u32 = 0x8310_20F8;
pub const IOCTL_ENERGY_BATTERY_NIGHT_CHARGE: u32 = 0x8310_2150;
pub const IOCTL_ENERGY_KEYBOARD: u32 = 0x8310_2144;
pub const IOCTL_ENERGY_SMART_POWER: u32 = 0x8310_213C;
pub const IOCTL_KEY_WAIT_HANDLE: u32 = 0x8310_20D8;
pub const IOCTL_KEY_VALUE: u32 = 0x8310_20CC;
pub const IOCTL_DYTC: u32 = 0x831E_003C;

pub const IOCTL_IBMPMDRV_CHARGE_THRESHOLD_MODE: u32 = 0x0022_261C;
pub const IOCTL_IBMPMDRV_CHARGE_THRESHOLD_START_STATUS: u32 = 0x0022_262C;
pub const IOCTL_IBMPMDRV_CHARGE_THRESHOLD_START: u32 = 0x0022_2630;
pub const IOCTL_IBMPMDRV_CHARGE_THRESHOLD_STOP_STATUS: u32 = 0x0022_2634;
pub const IOCTL_IBMPMDRV_CHARGE_THRESHOLD_STOP: u32 = 0x0022_2638;

pub struct DeviceHandle(HANDLE);

// SAFETY: Win32 kernel device handles (`\\.\EnergyDrv`, `\\.\IBMPmDrv`, battery handles) are
// process-wide kernel objects safe to send and share across threads when synchronized.
unsafe impl Send for DeviceHandle {}
unsafe impl Sync for DeviceHandle {}

impl DeviceHandle {
    pub fn open(device_path: &'static str, read_write: bool) -> Result<Self, HwError> {
        let wide: Vec<u16> = device_path
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let access = if read_write {
            FILE_READ_DATA.0 | FILE_WRITE_DATA.0
        } else {
            FILE_READ_DATA.0
        };

        // SAFETY: Opening existing kernel driver symlink with standard shared read/write flags.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(wide.as_ptr()),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }
        .map_err(|e| HwError::Ioctl {
            device: device_path,
            message: format!("CreateFileW failed: {e}"),
        })?;

        if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
            return Err(HwError::Ioctl {
                device: device_path,
                message: "invalid device handle".to_string(),
            });
        }

        Ok(Self(handle))
    }

    pub fn from_raw_handle(handle: HANDLE) -> Option<Self> {
        if handle == INVALID_HANDLE_VALUE || handle.is_invalid() || handle.0.is_null() {
            None
        } else {
            Some(Self(handle))
        }
    }

    pub fn raw(&self) -> HANDLE {
        self.0
    }

    pub fn ioctl<In: Copy, Out: Copy>(
        &self,
        device_name: &'static str,
        code: u32,
        input: &In,
    ) -> Result<Out, HwError> {
        let mut out = MaybeUninit::<Out>::zeroed();
        let mut returned: u32 = 0;

        // SAFETY: `self.0` is an open Win32 device handle; `input` and `out` are sized by
        // `size_of::<In>()` and `size_of::<Out>()` respectively and valid for this synchronous call.
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                Some((input as *const In).cast::<c_void>()),
                size_of::<In>() as u32,
                Some(out.as_mut_ptr().cast::<c_void>()),
                size_of::<Out>() as u32,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| HwError::Ioctl {
            device: device_name,
            message: format!("DeviceIoControl(0x{code:08X}) failed: {e}"),
        })?;

        // SAFETY: `DeviceIoControl` succeeded and `Out: Copy` is plain old data zero-initialized before call.
        Ok(unsafe { out.assume_init() })
    }

    pub fn ioctl_in_only<In: Copy>(
        &self,
        device_name: &'static str,
        code: u32,
        input: &In,
    ) -> Result<(), HwError> {
        let mut returned: u32 = 0;
        // SAFETY: Synchronous DeviceIoControl with input buffer only.
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                Some((input as *const In).cast::<c_void>()),
                size_of::<In>() as u32,
                None,
                0,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| HwError::Ioctl {
            device: device_name,
            message: format!("DeviceIoControl(0x{code:08X}) failed: {e}"),
        })
    }

    pub fn ioctl_bytes(
        &self,
        device_name: &'static str,
        code: u32,
        input: &[u8],
        out_len: usize,
    ) -> Result<Vec<u8>, HwError> {
        let mut out = vec![0u8; out_len];
        let mut returned: u32 = 0;
        let in_ptr = if input.is_empty() {
            None
        } else {
            Some(input.as_ptr().cast::<c_void>())
        };
        let out_ptr = if out.is_empty() {
            None
        } else {
            Some(out.as_mut_ptr().cast::<c_void>())
        };

        // SAFETY: Input and output slices are valid for the duration of synchronous `DeviceIoControl`.
        unsafe {
            DeviceIoControl(
                self.0,
                code,
                in_ptr,
                input.len() as u32,
                out_ptr,
                out.len() as u32,
                Some(&mut returned),
                None,
            )
        }
        .map_err(|e| HwError::Ioctl {
            device: device_name,
            message: format!("DeviceIoControl(0x{code:08X}) failed: {e}"),
        })?;

        if returned as usize <= out.len() && returned > 0 {
            out.truncate(returned as usize);
        }
        Ok(out)
    }
}

impl Drop for DeviceHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE && !self.0.0.is_null() {
            // SAFETY: Owned handle closed once on drop.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub struct DriverHub {
    energy: Mutex<Option<DeviceHandle>>,
    ibm_pm: Mutex<Option<DeviceHandle>>,
}

impl Default for DriverHub {
    fn default() -> Self {
        Self {
            energy: Mutex::new(None),
            ibm_pm: Mutex::new(None),
        }
    }
}

impl DriverHub {
    pub fn with_energy<T, F>(&self, f: F) -> Result<T, HwError>
    where
        F: FnOnce(&DeviceHandle) -> Result<T, HwError>,
    {
        let mut guard = match self.energy.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.is_none() {
            *guard = Some(DeviceHandle::open(r"\\.\EnergyDrv", true)?);
        }
        match guard.as_ref() {
            Some(h) => f(h),
            None => Err(HwError::Unsupported(
                r"\\.\EnergyDrv unavailable".to_string(),
            )),
        }
    }

    pub fn with_ibm_pm<T, F>(&self, f: F) -> Result<T, HwError>
    where
        F: FnOnce(&DeviceHandle) -> Result<T, HwError>,
    {
        let mut guard = match self.ibm_pm.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if guard.is_none() {
            *guard = Some(DeviceHandle::open(r"\\.\IBMPmDrv", false)?);
        }
        match guard.as_ref() {
            Some(h) => f(h),
            None => Err(HwError::Unsupported(
                r"\\.\IBMPmDrv unavailable".to_string(),
            )),
        }
    }

    pub fn energy_ioctl<In: Copy, Out: Copy>(&self, code: u32, input: &In) -> Result<Out, HwError> {
        self.with_energy(|h| h.ioctl(r"\\.\EnergyDrv", code, input))
    }

    pub fn energy_ioctl_in_only<In: Copy>(&self, code: u32, input: &In) -> Result<(), HwError> {
        self.with_energy(|h| h.ioctl_in_only(r"\\.\EnergyDrv", code, input))
    }

    pub fn ibm_pm_ioctl<In: Copy, Out: Copy>(&self, code: u32, input: &In) -> Result<Out, HwError> {
        self.with_ibm_pm(|h| h.ioctl(r"\\.\IBMPmDrv", code, input))
    }
}
