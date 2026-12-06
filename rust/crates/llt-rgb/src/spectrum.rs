use llt_core::settings::types::RGBColor;
use serde::{Deserialize, Serialize};

use crate::RgbError;
use crate::hid::{self, ITE_VENDOR_ID, SPECTRUM_REPORT_LEN};

pub const SPECTRUM_REPORT_SIZE: usize = 960;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SpectrumOp {
    Compatibility = 0xD1,
    KeyCount = 0xC4,
    KeyPage = 0xC5,
    ProfileChange = 0xC8,
    ProfileDefault = 0xC9,
    Profile = 0xCA,
    EffectChange = 0xCB,
    Effect = 0xCC,
    GetBrightness = 0xCD,
    Brightness = 0xCE,
    AuroraStartStop = 0xD0,
    AuroraSendBitmap = 0xA1,
    GetLogoStatus = 0xA5,
    LogoStatus = 0xA6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectrumEffectType {
    SpiralRainbow = 1,
    RainbowWave = 2,
    ColorChange = 3,
    ColorPulse = 4,
    ColorWave = 5,
    Smooth = 6,
    Raining = 7,
    Ripples = 8,
    AudioRipple = 9,
    AudioBounce = 10,
    Always = 11,
    Lighting = 12,
    AuroraSync = 13,
    HorseRaceLamp = 20,
    Breath = 21,
    Wave = 22,
}

impl SpectrumEffectType {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::SpiralRainbow),
            2 => Some(Self::RainbowWave),
            3 => Some(Self::ColorChange),
            4 => Some(Self::ColorPulse),
            5 => Some(Self::ColorWave),
            6 => Some(Self::Smooth),
            7 => Some(Self::Raining),
            8 => Some(Self::Ripples),
            9 => Some(Self::AudioRipple),
            10 => Some(Self::AudioBounce),
            11 => Some(Self::Always),
            12 => Some(Self::Lighting),
            13 => Some(Self::AuroraSync),
            20 => Some(Self::HorseRaceLamp),
            21 => Some(Self::Breath),
            22 => Some(Self::Wave),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectrumSpeed {
    #[default]
    None = 0,
    Speed1 = 1,
    Speed2 = 2,
    Speed3 = 3,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectrumDirection {
    #[default]
    None = 0,
    BottomToTop = 1,
    TopToBottom = 2,
    RightToLeft = 3,
    LeftToRight = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectrumClockwise {
    #[default]
    None = 0,
    Clockwise = 1,
    CounterClockwise = 2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum SpectrumColorMode {
    #[default]
    None = 0,
    RandomColor = 1,
    ColorList = 2,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectrumEffect {
    pub effect_no: u8,
    pub effect_type: SpectrumEffectType,
    pub speed: SpectrumSpeed,
    pub direction: SpectrumDirection,
    pub clockwise: SpectrumClockwise,
    pub color_mode: SpectrumColorMode,
    pub colors: Vec<RGBColor>,
    pub key_codes: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpectrumProfileDescription {
    pub profile: u8,
    pub effects: Vec<SpectrumEffect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuroraKeyColor {
    pub key_code: u16,
    pub color: RGBColor,
}

pub fn build_simple_request(op: SpectrumOp, payload: &[u8]) -> [u8; SPECTRUM_REPORT_SIZE] {
    let mut buf = [0u8; SPECTRUM_REPORT_SIZE];
    buf[0] = 7;
    buf[1] = op as u8;
    buf[2] = 0xC0;
    buf[3] = 3;
    let max_copy = payload.len().min(SPECTRUM_REPORT_SIZE - 4);
    buf[4..4 + max_copy].copy_from_slice(&payload[..max_copy]);
    buf
}

/// Exact binary wire serializer matching `LENOVO_SPECTRUM_EFFECT_DESCRIPTION.ToBytes()` (`Native.cs:427-478`).
pub fn encode_effect_description(
    op: SpectrumOp,
    desc: &SpectrumProfileDescription,
) -> Result<[u8; SPECTRUM_REPORT_SIZE], RgbError> {
    let mut buf = [0u8; SPECTRUM_REPORT_SIZE];
    let mut pos = 0usize;

    let push_u8 = |b: &mut [u8], p: &mut usize, val: u8| -> Result<(), RgbError> {
        if *p >= b.len() {
            return Err(RgbError::InvalidInput(
                "Spectrum effect payload exceeds 960-byte HID report".to_string(),
            ));
        }
        b[*p] = val;
        *p += 1;
        Ok(())
    };

    push_u8(&mut buf, &mut pos, 7)?;
    push_u8(&mut buf, &mut pos, op as u8)?;
    // Length placeholder (filled at end as u16 LE = pos - 4)
    push_u8(&mut buf, &mut pos, 0)?;
    push_u8(&mut buf, &mut pos, 0)?;

    push_u8(&mut buf, &mut pos, desc.profile)?;
    push_u8(&mut buf, &mut pos, 1)?; // Unknown1
    push_u8(&mut buf, &mut pos, 1)?; // Unknown2

    for eff in &desc.effects {
        push_u8(&mut buf, &mut pos, eff.effect_no)?;
        // 13-byte LENOVO_SPECTRUM_EFFECT_HEADER
        push_u8(&mut buf, &mut pos, 0x06)?;
        push_u8(&mut buf, &mut pos, 0x01)?;
        push_u8(&mut buf, &mut pos, eff.effect_type as u8)?;
        push_u8(&mut buf, &mut pos, 0x02)?;
        push_u8(&mut buf, &mut pos, eff.speed as u8)?;
        push_u8(&mut buf, &mut pos, 0x03)?;
        push_u8(&mut buf, &mut pos, eff.clockwise as u8)?;
        push_u8(&mut buf, &mut pos, 0x04)?;
        push_u8(&mut buf, &mut pos, eff.direction as u8)?;
        push_u8(&mut buf, &mut pos, 0x05)?;
        push_u8(&mut buf, &mut pos, eff.color_mode as u8)?;
        push_u8(&mut buf, &mut pos, 0x06)?;
        push_u8(&mut buf, &mut pos, 0x00)?;

        let color_count = u8::try_from(eff.colors.len()).map_err(|_| {
            RgbError::InvalidInput("Spectrum effect has more than 255 colors".to_string())
        })?;
        push_u8(&mut buf, &mut pos, color_count)?;
        for c in &eff.colors {
            push_u8(&mut buf, &mut pos, c.r)?;
            push_u8(&mut buf, &mut pos, c.g)?;
            push_u8(&mut buf, &mut pos, c.b)?;
        }

        let key_count = u8::try_from(eff.key_codes.len()).map_err(|_| {
            RgbError::InvalidInput("Spectrum effect has more than 255 keys".to_string())
        })?;
        push_u8(&mut buf, &mut pos, key_count)?;
        for &kc in &eff.key_codes {
            let le = kc.to_le_bytes();
            push_u8(&mut buf, &mut pos, le[0])?;
            push_u8(&mut buf, &mut pos, le[1])?;
        }
    }

    let payload_len = u16::try_from(pos.saturating_sub(4)).unwrap_or(0);
    buf[2..4].copy_from_slice(&payload_len.to_le_bytes());
    Ok(buf)
}

/// Exact binary decoder matching `LENOVO_SPECTRUM_EFFECT_DESCRIPTION.FromBytes()` (`Native.cs:359-425`).
pub fn decode_effect_description(bytes: &[u8]) -> Result<SpectrumProfileDescription, RgbError> {
    if bytes.len() < 8 {
        return Err(RgbError::InvalidInput(
            "Spectrum response shorter than 8 bytes".to_string(),
        ));
    }

    let profile = bytes[4];
    let mut pos = 7usize;
    let mut effects = Vec::new();
    let mut last_effect_no = 1u8;

    while pos < bytes.len() {
        let effect_no = bytes[pos];
        pos += 1;
        if effect_no < last_effect_no {
            break;
        }
        last_effect_no = effect_no;

        if pos + 14 > bytes.len() {
            break;
        }
        // 13-byte header: [0x6, 0x1, type, 0x2, speed, 0x3, cw, 0x4, dir, 0x5, colorMode, 0x6, 0x0]
        let effect_type = SpectrumEffectType::from_u8(bytes[pos + 2]).ok_or_else(|| {
            RgbError::InvalidInput(format!("unknown Spectrum effect type {}", bytes[pos + 2]))
        })?;
        let speed = match bytes[pos + 4] {
            1 => SpectrumSpeed::Speed1,
            2 => SpectrumSpeed::Speed2,
            3 => SpectrumSpeed::Speed3,
            _ => SpectrumSpeed::None,
        };
        let clockwise = match bytes[pos + 6] {
            1 => SpectrumClockwise::Clockwise,
            2 => SpectrumClockwise::CounterClockwise,
            _ => SpectrumClockwise::None,
        };
        let direction = match bytes[pos + 8] {
            1 => SpectrumDirection::BottomToTop,
            2 => SpectrumDirection::TopToBottom,
            3 => SpectrumDirection::RightToLeft,
            4 => SpectrumDirection::LeftToRight,
            _ => SpectrumDirection::None,
        };
        let color_mode = match bytes[pos + 10] {
            1 => SpectrumColorMode::RandomColor,
            2 => SpectrumColorMode::ColorList,
            _ => SpectrumColorMode::None,
        };
        pos += 13;

        let color_count = bytes[pos] as usize;
        pos += 1;
        if pos + color_count * 3 + 1 > bytes.len() {
            return Err(RgbError::InvalidInput(
                "truncated Spectrum color list".to_string(),
            ));
        }
        let mut colors = Vec::with_capacity(color_count);
        for _ in 0..color_count {
            colors.push(RGBColor {
                r: bytes[pos],
                g: bytes[pos + 1],
                b: bytes[pos + 2],
            });
            pos += 3;
        }

        let key_count = bytes[pos] as usize;
        pos += 1;
        if pos + key_count * 2 > bytes.len() {
            return Err(RgbError::InvalidInput(
                "truncated Spectrum key list".to_string(),
            ));
        }
        let mut key_codes = Vec::with_capacity(key_count);
        for _ in 0..key_count {
            let kc = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
            key_codes.push(kc);
            pos += 2;
        }

        effects.push(SpectrumEffect {
            effect_no,
            effect_type,
            speed,
            direction,
            clockwise,
            color_mode,
            colors,
            key_codes,
        });
    }

    Ok(SpectrumProfileDescription { profile, effects })
}

pub fn encode_aurora_bitmap(items: &[AuroraKeyColor]) -> [u8; SPECTRUM_REPORT_SIZE] {
    let mut buf = build_simple_request(SpectrumOp::AuroraSendBitmap, &[]);
    let mut pos = 4usize;
    for item in items {
        if pos + 5 > SPECTRUM_REPORT_SIZE {
            break;
        }
        let le = item.key_code.to_le_bytes();
        buf[pos] = le[0];
        buf[pos + 1] = le[1];
        buf[pos + 2] = item.color.r;
        buf[pos + 3] = item.color.g;
        buf[pos + 4] = item.color.b;
        pos += 5;
    }
    buf
}

pub struct SpectrumController;

impl SpectrumController {
    fn open_device() -> Result<hid::HidDeviceInfo, RgbError> {
        let mut devices = hid::find_hid_devices(ITE_VENDOR_ID, None, SPECTRUM_REPORT_LEN)?;
        for dev in devices.drain(..) {
            let req = build_simple_request(SpectrumOp::Compatibility, &[]);
            if hid::set_feature_report(&dev.handle, &req).is_ok() {
                let mut resp = [0u8; SPECTRUM_REPORT_SIZE];
                resp[0] = 7;
                if hid::get_feature_report(&dev.handle, &mut resp).is_ok() && resp[4] == 0 {
                    return Ok(dev);
                }
            }
        }
        Err(RgbError::Unsupported(
            "Spectrum per-key RGB keyboard not found".to_string(),
        ))
    }

    pub fn is_supported() -> bool {
        Self::open_device().is_ok()
    }

    pub fn get_profile() -> Result<i32, RgbError> {
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::Profile, &[]);
        hid::set_feature_report(&dev.handle, &req)?;
        let mut resp = [0u8; SPECTRUM_REPORT_SIZE];
        resp[0] = 7;
        hid::get_feature_report(&dev.handle, &mut resp)?;
        Ok(i32::from(resp[4]))
    }

    pub fn set_profile(profile: i32) -> Result<(), RgbError> {
        if !(1..=6).contains(&profile) {
            return Err(RgbError::InvalidInput(format!(
                "Spectrum profile {profile} out of range 1..=6"
            )));
        }
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::ProfileChange, &[profile as u8]);
        hid::set_feature_report(&dev.handle, &req)
    }

    pub fn get_brightness() -> Result<i32, RgbError> {
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::GetBrightness, &[]);
        hid::set_feature_report(&dev.handle, &req)?;
        let mut resp = [0u8; SPECTRUM_REPORT_SIZE];
        resp[0] = 7;
        hid::get_feature_report(&dev.handle, &mut resp)?;
        Ok(i32::from(resp[4]))
    }

    pub fn set_brightness(brightness: i32) -> Result<(), RgbError> {
        if !(0..=9).contains(&brightness) {
            return Err(RgbError::InvalidInput(format!(
                "Spectrum brightness {brightness} out of range 0..=9"
            )));
        }
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::Brightness, &[brightness as u8]);
        hid::set_feature_report(&dev.handle, &req)
    }

    pub fn get_logo_status() -> Result<bool, RgbError> {
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::GetLogoStatus, &[]);
        hid::set_feature_report(&dev.handle, &req)?;
        let mut resp = [0u8; SPECTRUM_REPORT_SIZE];
        resp[0] = 7;
        hid::get_feature_report(&dev.handle, &mut resp)?;
        Ok(resp[4] == 1)
    }

    pub fn set_logo_status(on: bool) -> Result<(), RgbError> {
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::LogoStatus, &[u8::from(on)]);
        hid::set_feature_report(&dev.handle, &req)
    }

    pub fn get_profile_effects(profile: u8) -> Result<SpectrumProfileDescription, RgbError> {
        let dev = Self::open_device()?;
        let req = build_simple_request(SpectrumOp::Effect, &[profile]);
        hid::set_feature_report(&dev.handle, &req)?;
        let mut resp = [0u8; SPECTRUM_REPORT_SIZE];
        resp[0] = 7;
        hid::get_feature_report(&dev.handle, &mut resp)?;
        decode_effect_description(&resp)
    }

    pub fn set_profile_effects(desc: &SpectrumProfileDescription) -> Result<(), RgbError> {
        let dev = Self::open_device()?;
        let req = encode_effect_description(SpectrumOp::EffectChange, desc)?;
        hid::set_feature_report(&dev.handle, &req)
    }

    pub fn set_aurora_mode(start: bool, profile: u8) -> Result<(), RgbError> {
        let dev = Self::open_device()?;
        let flag = if start { 1u8 } else { 2u8 };
        let req = build_simple_request(SpectrumOp::AuroraStartStop, &[flag, profile]);
        hid::set_feature_report(&dev.handle, &req)
    }

    pub fn send_aurora_bitmap(items: &[AuroraKeyColor]) -> Result<(), RgbError> {
        let dev = Self::open_device()?;
        let req = encode_aurora_bitmap(items);
        hid::set_feature_report(&dev.handle, &req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_effect_description_roundtrip_matches_native_cs() {
        let desc = SpectrumProfileDescription {
            profile: 2,
            effects: vec![SpectrumEffect {
                effect_no: 1,
                effect_type: SpectrumEffectType::ColorWave,
                speed: SpectrumSpeed::Speed2,
                direction: SpectrumDirection::LeftToRight,
                clockwise: SpectrumClockwise::None,
                color_mode: SpectrumColorMode::ColorList,
                colors: vec![RGBColor::RED, RGBColor::TEAL],
                key_codes: vec![0x001E, 0x0030, 0x002E],
            }],
        };

        let bytes = encode_effect_description(SpectrumOp::EffectChange, &desc)
            .unwrap_or([0u8; SPECTRUM_REPORT_SIZE]);
        assert_eq!(bytes[0], 7);
        assert_eq!(bytes[1], SpectrumOp::EffectChange as u8);
        assert_eq!(bytes[4], 2);

        let decoded = decode_effect_description(&bytes);
        assert_eq!(decoded.ok(), Some(desc));
    }

    #[test]
    fn spectrum_aurora_bitmap_encodes_key_rgb_tuples() {
        let report = encode_aurora_bitmap(&[AuroraKeyColor {
            key_code: 0x0102,
            color: RGBColor {
                r: 10,
                g: 20,
                b: 30,
            },
        }]);
        assert_eq!(
            &report[0..4],
            &[7, SpectrumOp::AuroraSendBitmap as u8, 0xC0, 3]
        );
        assert_eq!(&report[4..9], &[0x02, 0x01, 10, 20, 30]);
    }
}
