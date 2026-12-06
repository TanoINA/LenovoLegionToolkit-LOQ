use std::time::Duration;

use llt_core::settings::types::{MacroDirection, MacroEvent, MacroSequence, MacroSource};

use crate::MacroError;

/// Allowed hotkey trigger range matching C# `MacroController.AllowedKeys`: `VK_NUMPAD0..=VK_NUMPAD9`.
pub const ALLOWED_TRIGGER_KEYS: &[u64] =
    &[0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69];
pub const MAGIC_EXTRA_INFO: usize = 1337;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MacroIdentifier {
    pub source: MacroSource,
    pub key: u64,
}

impl MacroIdentifier {
    pub fn to_json_key(self) -> String {
        let src = match self.source {
            MacroSource::Unknown => "Unknown",
            MacroSource::Keyboard => "Keyboard",
            MacroSource::Mouse => "Mouse",
        };
        format!("{src},{}", self.key)
    }

    pub fn from_json_key(raw: &str) -> Result<Self, MacroError> {
        let (src_str, key_str) = raw.split_once(',').ok_or_else(|| {
            MacroError::InvalidData(format!("invalid MacroIdentifier key '{raw}'"))
        })?;
        let source = match src_str.trim() {
            "Unknown" | "0" => MacroSource::Unknown,
            "Keyboard" | "1" => MacroSource::Keyboard,
            "Mouse" | "2" => MacroSource::Mouse,
            other => {
                return Err(MacroError::InvalidData(format!(
                    "unknown MacroSource '{other}'"
                )));
            }
        };
        let key = key_str
            .trim()
            .parse::<u64>()
            .map_err(|_| MacroError::InvalidData(format!("invalid macro key '{key_str}'")))?;
        Ok(Self { source, key })
    }
}

pub fn format_point(x: i32, y: i32) -> String {
    format!("{x}, {y}")
}

pub fn parse_point(raw: &str) -> (i32, i32) {
    let Some((xs, ys)) = raw.split_once(',') else {
        return (0, 0);
    };
    let x = xs.trim().parse::<i32>().unwrap_or(0);
    let y = ys.trim().parse::<i32>().unwrap_or(0);
    (x, y)
}

/// Parses .NET `TimeSpan` constant format `"[-][d.]hh:mm:ss[.fffffff]"` into a non-negative `Duration`.
pub fn parse_timespan(raw: &str) -> Duration {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return Duration::ZERO;
    }

    let (days, rest) = if let Some((d, r)) = trimmed.split_once('.') {
        if d.contains(':') {
            (0u64, trimmed)
        } else {
            (d.parse::<u64>().unwrap_or(0), r)
        }
    } else {
        (0u64, trimmed)
    };

    let mut parts = rest.split(':');
    let hours = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let mins = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let secs_part = parts.next().unwrap_or("0");

    let (secs, nanos) = if let Some((s, frac)) = secs_part.split_once('.') {
        let secs_val = s.parse::<u64>().unwrap_or(0);
        // Scale fractional digits to nanoseconds (9 digits)
        let mut padded = frac.chars().take(9).collect::<String>();
        while padded.len() < 9 {
            padded.push('0');
        }
        let nanos_val = padded.parse::<u32>().unwrap_or(0);
        (secs_val, nanos_val)
    } else {
        (secs_part.parse::<u64>().unwrap_or(0), 0u32)
    };

    let total_secs = days
        .saturating_mul(86_400)
        .saturating_add(hours.saturating_mul(3_600))
        .saturating_add(mins.saturating_mul(60))
        .saturating_add(secs);
    Duration::new(total_secs, nanos)
}

pub fn format_timespan(dur: Duration) -> String {
    let total_secs = dur.as_secs();
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    let ticks = dur.subsec_nanos() / 100; // .NET TimeSpan has 100ns ticks (7 decimal places)
    if ticks == 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{hours:02}:{mins:02}:{secs:02}.{ticks:07}")
    }
}

/// Removes trailing `Down` events that have no matching subsequent `Up` event (`ClearDownsWithoutUps`).
pub fn sanitize_sequence(seq: &MacroSequence) -> MacroSequence {
    let Some(ref events) = seq.events else {
        return seq.clone();
    };
    let mut cleaned = Vec::with_capacity(events.len());
    for (i, ev) in events.iter().enumerate() {
        if ev.direction == MacroDirection::Down {
            let has_up = events[i + 1..].iter().any(|later| {
                later.direction == MacroDirection::Up
                    && later.source == ev.source
                    && later.key == ev.key
            });
            if !has_up {
                continue;
            }
        }
        cleaned.push(ev.clone());
    }
    MacroSequence {
        events: Some(cleaned),
        ..seq.clone()
    }
}

pub fn is_event_undefined(ev: &MacroEvent) -> bool {
    ev.source == MacroSource::Unknown || ev.direction == MacroDirection::Unknown
}
