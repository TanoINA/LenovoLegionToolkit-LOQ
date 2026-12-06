use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

use crate::HwError;

struct ComScope(bool);

impl ComScope {
    fn enter() -> Result<Self, HwError> {
        // SAFETY: Initializes COM for calling thread; tolerates existing STA apartment.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self(true))
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self(false))
        } else {
            Err(HwError::Win32 {
                op: "CoInitializeEx(Audio)",
                message: hr.message(),
            })
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balances successful `CoInitializeEx`.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn for_each_endpoint<F>(flow: EDataFlow, mut f: F) -> Result<usize, HwError>
where
    F: FnMut(&IAudioEndpointVolume) -> Result<(), HwError>,
{
    let _com = ComScope::enter()?;
    // SAFETY: Creates Windows Core Audio `MMDeviceEnumerator`.
    let enumerator: IMMDeviceEnumerator = unsafe {
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
    .map_err(|e| HwError::Win32 {
        op: "CoCreateInstance(MMDeviceEnumerator)",
        message: e.to_string(),
    })?;

    // SAFETY: Enumerates active audio endpoints matching `flow`.
    let collection =
        unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }.map_err(|e| {
            HwError::Win32 {
                op: "EnumAudioEndpoints",
                message: e.to_string(),
            }
        })?;

    let count = unsafe { collection.GetCount() }.map_err(|e| HwError::Win32 {
        op: "IMMDeviceCollection::GetCount",
        message: e.to_string(),
    })?;

    let mut visited = 0usize;
    for i in 0..count {
        if let Ok(device) = unsafe { collection.Item(i) }
            && let Ok(vol) = unsafe { device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) }
        {
            f(&vol)?;
            visited += 1;
        }
    }
    Ok(visited)
}

pub fn is_microphone_muted() -> Result<bool, HwError> {
    let mut all_muted = true;
    let count = for_each_endpoint(eCapture, |vol| {
        // SAFETY: Queries active capture endpoint mute state.
        let muted = unsafe { vol.GetMute() }
            .map_err(|e| HwError::Win32 {
                op: "IAudioEndpointVolume::GetMute(Capture)",
                message: e.to_string(),
            })?
            .as_bool();
        all_muted &= muted;
        Ok(())
    })?;
    if count == 0 {
        return Err(HwError::Unsupported(
            "no active capture audio endpoints".to_string(),
        ));
    }
    Ok(all_muted)
}

pub fn set_microphone_muted(muted: bool) -> Result<(), HwError> {
    let count = for_each_endpoint(eCapture, |vol| {
        // SAFETY: Sets mute state on active capture endpoint.
        unsafe { vol.SetMute(muted, std::ptr::null()) }.map_err(|e| HwError::Win32 {
            op: "IAudioEndpointVolume::SetMute(Capture)",
            message: e.to_string(),
        })
    })?;
    if count == 0 {
        return Err(HwError::Unsupported(
            "no active capture audio endpoints".to_string(),
        ));
    }
    Ok(())
}

pub fn is_speaker_muted() -> Result<bool, HwError> {
    let mut all_muted = true;
    let count = for_each_endpoint(eRender, |vol| {
        // SAFETY: Queries active render endpoint mute state.
        let muted = unsafe { vol.GetMute() }
            .map_err(|e| HwError::Win32 {
                op: "IAudioEndpointVolume::GetMute(Render)",
                message: e.to_string(),
            })?
            .as_bool();
        all_muted &= muted;
        Ok(())
    })?;
    if count == 0 {
        return Err(HwError::Unsupported(
            "no active render audio endpoints".to_string(),
        ));
    }
    Ok(all_muted)
}

pub fn set_speaker_muted(muted: bool) -> Result<(), HwError> {
    let count = for_each_endpoint(eRender, |vol| {
        // SAFETY: Sets mute state on active render endpoint.
        unsafe { vol.SetMute(muted, std::ptr::null()) }.map_err(|e| HwError::Win32 {
            op: "IAudioEndpointVolume::SetMute(Render)",
            message: e.to_string(),
        })
    })?;
    if count == 0 {
        return Err(HwError::Unsupported(
            "no active render audio endpoints".to_string(),
        ));
    }
    Ok(())
}

pub fn set_speaker_volume_percent(percent: u8) -> Result<(), HwError> {
    let scalar = (f32::from(percent.min(100)) / 100.0).clamp(0.0, 1.0);
    let count = for_each_endpoint(eRender, |vol| {
        // SAFETY: Sets scalar volume level [0.0..1.0] on active render endpoint.
        unsafe { vol.SetMasterVolumeLevelScalar(scalar, std::ptr::null()) }.map_err(|e| {
            HwError::Win32 {
                op: "IAudioEndpointVolume::SetMasterVolumeLevelScalar",
                message: e.to_string(),
            }
        })
    })?;
    if count == 0 {
        return Err(HwError::Unsupported(
            "no active render audio endpoints".to_string(),
        ));
    }
    Ok(())
}
