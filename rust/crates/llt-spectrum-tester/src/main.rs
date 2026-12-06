//! Pure-Rust port of `LenovoLegionToolkit.SpectrumTester` (`SpectrumTester.exe`).
//! Performs raw 960-byte HID feature report diagnostics (`0xD1`, `0xC6`, `0x04`, `0xC7`, `0xC4`, `0xC5`),
//! brightness sweep (`0..=9..=0`), and white-key keycode scanner against Lenovo Spectrum keyboards.

use std::io::{self, IsTerminal, Read};
use std::thread;
use std::time::Duration;

use clap::Parser;
use llt_rgb::hid::{
    HidDeviceInfo, ITE_VENDOR_ID, SPECTRUM_REPORT_LEN, find_hid_devices, get_feature_report,
    set_feature_report,
};
use llt_rgb::spectrum::SPECTRUM_REPORT_SIZE;

#[derive(Parser, Debug)]
#[command(
    name = "llt-spectrum-tester",
    version,
    about = "SpectrumTester - Lenovo Spectrum Per-Key RGB HID Diagnostic Tool (Pure Rust)"
)]
struct Cli {
    /// Skip interactive prompts and run read-only diagnostics only.
    #[arg(long)]
    non_interactive: bool,

    /// Also run the brightness sweep test (0..9..0) and white-key scanner.
    #[arg(long)]
    run_active_tests: bool,
}

/// Builds a 960-byte `LENOVO_SPECTRUM_GENERIC_REQUEST` packet matching `SpectrumTester/Program.cs`.
pub fn build_generic_request(op: u8, val1: u8, val2: u8) -> [u8; SPECTRUM_REPORT_SIZE] {
    let mut buf = [0u8; SPECTRUM_REPORT_SIZE];
    buf[0] = 0x07; // Report ID / Head
    buf[1] = op;
    buf[2] = 0xC0; // Size byte
    buf[3] = 0x03; // Tail
    buf[4] = val1;
    buf[5] = val2;
    buf
}

/// Decodes Spectrum layout type from `0xC4 7` response bytes `[6]` & `[5]`.
pub fn decode_spectrum_layout(res: &[u8]) -> &'static str {
    let b6 = res.get(6).copied().unwrap_or(0);
    let b5 = res.get(5).copied().unwrap_or(0);
    match (b6, b5) {
        (22, 9) => "Full",
        (20, 8) => "KeyboardAndFront",
        (20, 7) => "KeyboardOnly",
        _ => "Unknown",
    }
}

/// Extracts keycodes whose RGB color is pure white (`#FFFFFF`) from a 960-byte `LENOVO_SPECTRUM_STATE` report.
pub fn find_white_keycodes(state_report: &[u8]) -> Vec<u16> {
    let mut keys = Vec::new();
    // Header = 4 bytes, followed by 191 entries of 5 bytes (`u16 LE key`, `u8 r`, `u8 g`, `u8 b`).
    let payload = state_report.get(4..4 + 191 * 5).unwrap_or(&[]);
    for chunk in payload.as_chunks::<5>().0 {
        let key = u16::from_le_bytes([chunk[0], chunk[1]]);
        if key != 0 && chunk[2] == 255 && chunk[3] == 255 && chunk[4] == 255 {
            keys.push(key);
        }
    }
    keys
}

fn print_hex_report(bytes: &[u8]) {
    let len = (bytes.get(2).copied().unwrap_or(0) as usize + 4).min(bytes.len());
    for row in bytes[..len].chunks(16) {
        let line = row
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(" ");
        println!("  {line}");
    }
}

fn send_and_read(dev: &HidDeviceInfo, op: u8, v1: u8, v2: u8) -> Result<Vec<u8>, String> {
    let req = build_generic_request(op, v1, v2);
    set_feature_report(&dev.handle, &req).map_err(|e| e.to_string())?;
    let mut res = vec![0u8; SPECTRUM_REPORT_SIZE];
    res[0] = 0x07;
    get_feature_report(&dev.handle, &mut res).map_err(|e| e.to_string())?;
    Ok(res)
}

fn wait_keypress(non_interactive: bool, msg: &str) {
    if non_interactive || !io::stdin().is_terminal() {
        return;
    }
    println!("{msg}");
    let mut b = [0u8; 1];
    let _ = io::stdin().read(&mut b);
}

fn main() {
    let cli = Cli::parse();

    println!("SpectrumTester (Pure Rust) - Lenovo Spectrum HID Diagnostics");
    println!("  1. Make sure Vantage and Lenovo Legion Toolkit are closed.");
    println!("  2. Set keyboard brightness to maximum.");
    wait_keypress(cli.non_interactive, "Press Enter to continue...");

    println!("Finding Spectrum keyboard...");
    let devices = find_hid_devices(ITE_VENDOR_ID, None, SPECTRUM_REPORT_LEN).unwrap_or_default();

    let Some(dev) = devices.first() else {
        println!("No Spectrum keyboard found.");
        return;
    };
    println!(
        "Spectrum keyboard found (VID=0x{:04X}, PID=0x{:04X})",
        dev.vendor_id, dev.product_id
    );
    println!();

    for (label, op, v1, v2) in [
        ("0xD1", 0xD1u8, 0u8, 0u8),
        ("0xC6", 0xC6, 0, 0),
        ("0x04", 0x04, 0, 0),
        ("0xC7", 0xC7, 0, 0),
        ("0xC4 7", 0xC4, 7, 0),
        ("0xC4 8", 0xC4, 8, 0),
    ] {
        println!("Reading response for {label}...");
        match send_and_read(dev, op, v1, v2) {
            Ok(res) => {
                print_hex_report(&res);
                if op == 0xD1 {
                    println!(
                        "  {}",
                        if res.get(4) == Some(&0) {
                            "Keyboard is RGB."
                        } else {
                            "Not compatible."
                        }
                    );
                } else if op == 0xC4 && v1 == 7 {
                    println!("  Layout is {}.", decode_spectrum_layout(&res));
                }
            }
            Err(e) => println!("  Reading {label} failed: {e}"),
        }
        println!();
    }

    for i in 0..10u8 {
        println!("Reading response for 0xC5 7 {i}...");
        match send_and_read(dev, 0xC5, 7, i) {
            Ok(res) => print_hex_report(&res),
            Err(e) => println!("  Failed: {e}"),
        }
    }
    println!("Reading response for 0xC5 8...");
    if let Ok(res) = send_and_read(dev, 0xC5, 8, 0) {
        print_hex_report(&res);
    }
    println!("Reading config complete.");

    if cli.run_active_tests || (!cli.non_interactive && io::stdin().is_terminal()) {
        wait_keypress(
            cli.non_interactive,
            "\n*** TEST 1: Brightness sweep (0..9..0) *** Press Enter to start...",
        );
        for level in [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0] {
            println!("Setting brightness level to {level}...");
            let req = build_generic_request(0xCE, level, 0);
            let _ = set_feature_report(&dev.handle, &req);
            thread::sleep(Duration::from_millis(250));
        }

        wait_keypress(
            cli.non_interactive,
            "\n*** TEST 2: White key (#FFFFFF) scanner *** Press Enter to start...",
        );
        for iter in 1..=5 {
            let mut state_buf = vec![0u8; SPECTRUM_REPORT_SIZE];
            state_buf[0] = 0x07;
            if get_feature_report(&dev.handle, &mut state_buf).is_ok() {
                let keys = find_white_keycodes(&state_buf);
                if keys.is_empty() {
                    println!("[{iter}/5] No white keys found");
                } else {
                    let hex = keys
                        .iter()
                        .map(|k| format!("0x{k:04X}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("[{iter}/5] White keys found: {hex}");
                }
            }
            thread::sleep(Duration::from_secs(1));
        }
    }

    println!("Test complete.");
}

#[cfg(test)]
#[allow(clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_tester_request_layout_and_white_key_decoder_match_csharp() {
        let req = build_generic_request(0xC4, 7, 0);
        assert_eq!(req.len(), 960);
        assert_eq!(&req[0..6], &[0x07, 0xC4, 0xC0, 0x03, 0x07, 0x00]);

        let mut layout_full = [0u8; 16];
        layout_full[5] = 9;
        layout_full[6] = 22;
        assert_eq!(decode_spectrum_layout(&layout_full), "Full");
        layout_full[5] = 8;
        layout_full[6] = 20;
        assert_eq!(decode_spectrum_layout(&layout_full), "KeyboardAndFront");
        layout_full[5] = 7;
        layout_full[6] = 20;
        assert_eq!(decode_spectrum_layout(&layout_full), "KeyboardOnly");

        let mut state = vec![0u8; 960];
        // Entry 0: key 0x002A = white (255,255,255)
        state[4] = 0x2A;
        state[5] = 0x00;
        state[6] = 255;
        state[7] = 255;
        state[8] = 255;
        // Entry 1: key 0x002B = red (255,0,0) -> excluded
        state[9] = 0x2B;
        state[11] = 255;
        assert_eq!(find_white_keycodes(&state), vec![0x002A]);
    }
}
