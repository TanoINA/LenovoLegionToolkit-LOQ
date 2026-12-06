use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory6,
};

use crate::HwError;

pub const NVIDIA_VENDOR_ID: u32 = 0x10DE;
pub const AMD_VENDOR_ID: u32 = 0x1002;
pub const INTEL_VENDOR_ID: u32 = 0x8086;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DxgiAdapterSummary {
    pub description: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub dedicated_video_memory_mb: u64,
    pub is_nvidia: bool,
}

pub fn enumerate_dxgi_adapters() -> Result<Vec<DxgiAdapterSummary>, HwError> {
    // SAFETY: Creates DXGI 1.6 factory for adapter enumeration.
    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
        .map_err(|e| HwError::Win32 {
            op: "CreateDXGIFactory2",
            message: e.to_string(),
        })?;

    let mut out = Vec::new();
    for idx in 0u32..16 {
        // SAFETY: Enumerates hardware adapters until DXGI_ERROR_NOT_FOUND.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..end]);
            out.push(DxgiAdapterSummary {
                description: name,
                vendor_id: desc.VendorId,
                device_id: desc.DeviceId,
                dedicated_video_memory_mb: (desc.DedicatedVideoMemory as u64) / (1024 * 1024),
                is_nvidia: desc.VendorId == NVIDIA_VENDOR_ID,
            });
        }
    }
    Ok(out)
}

fn find_nvidia_adapter() -> Result<IDXGIAdapter1, HwError> {
    // SAFETY: Creates DXGI factory and finds first NVIDIA (0x10DE) adapter.
    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
        .map_err(|e| HwError::Win32 {
            op: "CreateDXGIFactory2",
            message: e.to_string(),
        })?;

    for idx in 0u32..16 {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(idx) }) else {
            break;
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() }
            && desc.VendorId == NVIDIA_VENDOR_ID
        {
            return Ok(adapter);
        }
    }
    Err(HwError::Unsupported(
        "no NVIDIA DXGI adapter (0x10DE) found".to_string(),
    ))
}

fn create_dummy_d3d11_device(
    adapter: &IDXGIAdapter1,
) -> Result<(ID3D11Device, ID3D11DeviceContext), HwError> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;

    // SAFETY: Mirrors C# `DgpuAwakeManager`: D3D11CreateDevice with D3D_DRIVER_TYPE_UNKNOWN,
    // BGRA_SUPPORT, and D3D11_SDK_VERSION (7) on the NVIDIA DXGI adapter.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .map_err(|e| HwError::Win32 {
        op: "D3D11CreateDevice(NVIDIA)",
        message: e.to_string(),
    })?;

    match (device, context) {
        (Some(d), Some(c)) => Ok((d, c)),
        _ => Err(HwError::Win32 {
            op: "D3D11CreateDevice(NVIDIA)",
            message: "returned null device or context".to_string(),
        }),
    }
}

/// LOQ dGPU Wake-Pulse & Keep-Awake manager (`DgpuAwakeManager.cs` parity).
pub struct DgpuAwakeManager {
    pulsing: AtomicBool,
    keep_awake_device: std::sync::Mutex<Option<(ID3D11Device, ID3D11DeviceContext)>>,
}

// SAFETY: COM D3D11 device/context handles are synchronized behind `Mutex`.
unsafe impl Send for DgpuAwakeManager {}
unsafe impl Sync for DgpuAwakeManager {}

impl Default for DgpuAwakeManager {
    fn default() -> Self {
        Self {
            pulsing: AtomicBool::new(false),
            keep_awake_device: std::sync::Mutex::new(None),
        }
    }
}

impl DgpuAwakeManager {
    pub fn is_keep_awake_active(&self) -> bool {
        let guard = match self.keep_awake_device.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.is_some()
    }

    pub fn set_keep_awake(&self, enabled: bool) -> Result<(), HwError> {
        let mut guard = match self.keep_awake_device.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if !enabled {
            *guard = None;
            return Ok(());
        }
        if let Some((ref dev, _)) = *guard {
            // Validate device health via GetDeviceRemovedReason
            if unsafe { dev.GetDeviceRemovedReason() }.is_ok() {
                return Ok(());
            }
            *guard = None;
        }
        let adapter = find_nvidia_adapter()?;
        let pair = create_dummy_d3d11_device(&adapter)?;
        *guard = Some(pair);
        Ok(())
    }

    /// Wakes the NVIDIA dGPU for `duration` (default 3s on LOQ AC/Resume) so EC/firmware
    /// re-evaluates AC power budgets, then cleanly releases the D3D11 device.
    pub fn pulse_blocking(&self, duration: Duration) -> Result<bool, HwError> {
        if self.is_keep_awake_active() {
            return Ok(false);
        }
        if self
            .pulsing
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Ok(false);
        }

        let res = (|| {
            let adapter = find_nvidia_adapter()?;
            let (_dev, _ctx) = create_dummy_d3d11_device(&adapter)?;
            std::thread::sleep(duration);
            Ok(true)
        })();

        self.pulsing.store(false, Ordering::SeqCst);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_dxgi_adapter_enumeration_succeeds() {
        let adapters = enumerate_dxgi_adapters();
        assert!(
            adapters.is_ok(),
            "DXGI adapter enumeration failed: {adapters:?}"
        );
        if let Ok(list) = adapters {
            assert!(
                !list.is_empty(),
                "expected at least one DXGI display adapter"
            );
        }
    }
}
