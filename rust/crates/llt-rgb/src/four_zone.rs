use llt_core::settings::types::{
    RGBColor, RGBKeyboardBacklightBrightness, RGBKeyboardBacklightEffect,
    RGBKeyboardBacklightPreset, RGBKeyboardBacklightPresetDescription, RGBKeyboardBacklightSpeed,
    RGBKeyboardBacklightState,
};
use llt_hw::lenovo_wmi;

use crate::RgbError;
use crate::hid::{
    self, ITE_VENDOR_ID, RGB_4ZONE_PID_MASK, RGB_4ZONE_PID_MASKED, RGB_4ZONE_REPORT_LEN,
};

/// Exact 33-byte packed HID feature report matching C# `LENOVO_RGB_KEYBOARD_STATE` (`Native.cs:32-53`).
#[repr(C, packed)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LenovoRgbKeyboardState {
    pub header: [u8; 2],
    pub effect: u8,
    pub speed: u8,
    pub brightness: u8,
    pub zone1_rgb: [u8; 3],
    pub zone2_rgb: [u8; 3],
    pub zone3_rgb: [u8; 3],
    pub zone4_rgb: [u8; 3],
    pub padding: u8,
    pub wave_ltr: u8,
    pub wave_rtl: u8,
    pub unused: [u8; 13],
}

impl LenovoRgbKeyboardState {
    pub fn off() -> Self {
        Self {
            header: [0xCC, 0x16],
            effect: 0,
            speed: 0,
            brightness: 0,
            zone1_rgb: [0; 3],
            zone2_rgb: [0; 3],
            zone3_rgb: [0; 3],
            zone4_rgb: [0; 3],
            padding: 0,
            wave_ltr: 0,
            wave_rtl: 0,
            unused: [0; 13],
        }
    }

    pub fn from_preset(preset: &RGBKeyboardBacklightPresetDescription) -> Self {
        let effect = match preset.effect {
            RGBKeyboardBacklightEffect::Static => 1,
            RGBKeyboardBacklightEffect::Breath => 3,
            RGBKeyboardBacklightEffect::WaveRTL | RGBKeyboardBacklightEffect::WaveLTR => 4,
            RGBKeyboardBacklightEffect::Smooth => 6,
        };
        let speed = if preset.effect == RGBKeyboardBacklightEffect::Static {
            0
        } else {
            match preset.speed {
                RGBKeyboardBacklightSpeed::Slowest => 1,
                RGBKeyboardBacklightSpeed::Slow => 2,
                RGBKeyboardBacklightSpeed::Fast => 3,
                RGBKeyboardBacklightSpeed::Fastest => 4,
            }
        };
        let brightness = match preset.brightness {
            RGBKeyboardBacklightBrightness::Low => 1,
            RGBKeyboardBacklightBrightness::High => 2,
        };
        let (z1, z2, z3, z4) = if matches!(
            preset.effect,
            RGBKeyboardBacklightEffect::Static | RGBKeyboardBacklightEffect::Breath
        ) {
            (
                rgb_bytes(preset.zone1),
                rgb_bytes(preset.zone2),
                rgb_bytes(preset.zone3),
                rgb_bytes(preset.zone4),
            )
        } else {
            ([0xFF; 3], [0xFF; 3], [0xFF; 3], [0xFF; 3])
        };

        Self {
            header: [0xCC, 0x16],
            effect,
            speed,
            brightness,
            zone1_rgb: z1,
            zone2_rgb: z2,
            zone3_rgb: z3,
            zone4_rgb: z4,
            padding: 0,
            wave_ltr: u8::from(preset.effect == RGBKeyboardBacklightEffect::WaveLTR),
            wave_rtl: u8::from(preset.effect == RGBKeyboardBacklightEffect::WaveRTL),
            unused: [0; 13],
        }
    }

    pub fn to_bytes(&self) -> [u8; 33] {
        let mut out = [0u8; 33];
        out[0..2].copy_from_slice(&self.header);
        out[2] = self.effect;
        out[3] = self.speed;
        out[4] = self.brightness;
        out[5..8].copy_from_slice(&self.zone1_rgb);
        out[8..11].copy_from_slice(&self.zone2_rgb);
        out[11..14].copy_from_slice(&self.zone3_rgb);
        out[14..17].copy_from_slice(&self.zone4_rgb);
        out[17] = self.padding;
        out[18] = self.wave_ltr;
        out[19] = self.wave_rtl;
        out[20..33].copy_from_slice(&self.unused);
        out
    }
}

fn rgb_bytes(c: RGBColor) -> [u8; 3] {
    [c.r, c.g, c.b]
}

pub fn preset_to_cli_number(preset: RGBKeyboardBacklightPreset) -> i32 {
    match preset {
        RGBKeyboardBacklightPreset::Off => 0,
        RGBKeyboardBacklightPreset::One => 1,
        RGBKeyboardBacklightPreset::Two => 2,
        RGBKeyboardBacklightPreset::Three => 3,
        RGBKeyboardBacklightPreset::Four => 4,
    }
}

pub fn preset_from_cli_number(num: i32) -> Result<RGBKeyboardBacklightPreset, RgbError> {
    match num {
        0 => Ok(RGBKeyboardBacklightPreset::Off),
        1 => Ok(RGBKeyboardBacklightPreset::One),
        2 => Ok(RGBKeyboardBacklightPreset::Two),
        3 => Ok(RGBKeyboardBacklightPreset::Three),
        4 => Ok(RGBKeyboardBacklightPreset::Four),
        _ => Err(RgbError::InvalidInput("Invalid preset".to_string())),
    }
}

pub fn next_preset(current: RGBKeyboardBacklightPreset) -> RGBKeyboardBacklightPreset {
    match current {
        RGBKeyboardBacklightPreset::Off => RGBKeyboardBacklightPreset::One,
        RGBKeyboardBacklightPreset::One => RGBKeyboardBacklightPreset::Two,
        RGBKeyboardBacklightPreset::Two => RGBKeyboardBacklightPreset::Three,
        RGBKeyboardBacklightPreset::Three => RGBKeyboardBacklightPreset::Four,
        RGBKeyboardBacklightPreset::Four => RGBKeyboardBacklightPreset::Off,
    }
}

pub struct FourZoneRgbController;

impl FourZoneRgbController {
    pub fn is_supported() -> bool {
        hid::find_hid_devices(
            ITE_VENDOR_ID,
            Some((RGB_4ZONE_PID_MASK, RGB_4ZONE_PID_MASKED)),
            RGB_4ZONE_REPORT_LEN,
        )
        .is_ok_and(|list| !list.is_empty())
    }

    pub fn set_light_control_owner(enable: bool) -> Result<(), RgbError> {
        lenovo_wmi::gamezone::set_light_control_owner(i32::from(enable))?;
        Ok(())
    }

    pub fn apply_state(state: &RGBKeyboardBacklightState) -> Result<(), RgbError> {
        let report = match state.selected_preset {
            RGBKeyboardBacklightPreset::Off => LenovoRgbKeyboardState::off(),
            preset => {
                let desc = state.presets.get(&preset).cloned().unwrap_or_default();
                LenovoRgbKeyboardState::from_preset(&desc)
            }
        };
        Self::send_report(&report)
    }

    pub fn send_report(report: &LenovoRgbKeyboardState) -> Result<(), RgbError> {
        let devices = hid::find_hid_devices(
            ITE_VENDOR_ID,
            Some((RGB_4ZONE_PID_MASK, RGB_4ZONE_PID_MASKED)),
            RGB_4ZONE_REPORT_LEN,
        )?;
        let Some(dev) = devices.first() else {
            return Err(RgbError::Unsupported(
                "4-zone RGB keyboard HID device not found".to_string(),
            ));
        };
        let bytes = report.to_bytes();
        hid::set_feature_report(&dev.handle, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb_4zone_report_abi_size_and_bytes_match_csharp() {
        assert_eq!(std::mem::size_of::<LenovoRgbKeyboardState>(), 33);

        let desc = RGBKeyboardBacklightPresetDescription {
            effect: RGBKeyboardBacklightEffect::WaveRTL,
            speed: RGBKeyboardBacklightSpeed::Fast,
            brightness: RGBKeyboardBacklightBrightness::High,
            zone1: RGBColor::RED,
            zone2: RGBColor::GREEN,
            zone3: RGBColor::TEAL,
            zone4: RGBColor::PINK,
        };
        let bytes = LenovoRgbKeyboardState::from_preset(&desc).to_bytes();
        assert_eq!(&bytes[0..2], &[0xCC, 0x16]);
        assert_eq!(bytes[2], 4); // WaveRTL/WaveLTR
        assert_eq!(bytes[3], 3); // Fast
        assert_eq!(bytes[4], 2); // High
        assert_eq!(&bytes[5..8], &[0xFF, 0xFF, 0xFF]); // Wave uses white placeholder
        assert_eq!(bytes[18], 0); // WaveLTR
        assert_eq!(bytes[19], 1); // WaveRTL
    }
}
