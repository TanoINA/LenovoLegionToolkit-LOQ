use llt_core::settings::schemas::LampArraySettingsStore;
use llt_core::settings::types::{LampEffectType, RGBColor};
use serde::{Deserialize, Serialize};

/// Pure-Rust LampArray color renderer for Windows Dynamic Lighting / WinRT `LampArray` integration.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LampArrayState {
    pub is_available: bool,
    pub lamp_count: u32,
    pub settings: LampArraySettingsStore,
}

/// Evaluates an RGB frame for `lamp_count` lamps at normalized time `t_secs` for software-driven
/// LampArray effects (Static, Breathe, Rainbow, Wave) scaled by `brightness` in `[0.0, 1.0]`.
pub fn render_effect_frame(
    effect: LampEffectType,
    base_color: RGBColor,
    lamp_count: usize,
    t_secs: f64,
    speed: f64,
    brightness: f64,
) -> Vec<RGBColor> {
    let br = brightness.clamp(0.0, 1.0);
    let spd = speed.clamp(0.1, 10.0);
    let mut frame = Vec::with_capacity(lamp_count);

    for i in 0..lamp_count {
        let pos = if lamp_count > 1 {
            (i as f64) / ((lamp_count - 1) as f64)
        } else {
            0.0
        };
        let raw = match effect {
            LampEffectType::Static | LampEffectType::CustomPattern => base_color,
            LampEffectType::Breathe => {
                let phase = ((t_secs * spd * 2.0).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                scale_rgb(base_color, phase)
            }
            LampEffectType::Rainbow
            | LampEffectType::RainbowWave
            | LampEffectType::SpiralRainbow
            | LampEffectType::Wave => {
                let hue = ((pos * 360.0) + (t_secs * spd * 90.0)).rem_euclid(360.0);
                hsv_to_rgb(hue, 1.0, 1.0)
            }
            _ => base_color,
        };
        frame.push(scale_rgb(raw, br));
    }
    frame
}

fn scale_rgb(c: RGBColor, factor: f64) -> RGBColor {
    let f = factor.clamp(0.0, 1.0);
    RGBColor {
        r: (f64::from(c.r) * f).round() as u8,
        g: (f64::from(c.g) * f).round() as u8,
        b: (f64::from(c.b) * f).round() as u8,
    }
}

fn hsv_to_rgb(h: f64, s: f64, v: f64) -> RGBColor {
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    RGBColor {
        r: ((r1 + m) * 255.0).round() as u8,
        g: ((g1 + m) * 255.0).round() as u8,
        b: ((b1 + m) * 255.0).round() as u8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamp_array_frame_renders_expected_length_and_brightness() {
        let frame = render_effect_frame(
            LampEffectType::Static,
            RGBColor {
                r: 200,
                g: 100,
                b: 50,
            },
            16,
            0.0,
            1.0,
            0.5,
        );
        assert_eq!(frame.len(), 16);
        assert_eq!(
            frame[0],
            RGBColor {
                r: 100,
                g: 50,
                b: 25
            }
        );
    }
}
