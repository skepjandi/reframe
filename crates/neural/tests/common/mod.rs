#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared helpers for the model-in-the-loop tests.

use std::path::PathBuf;
use std::process::Command;

use reframe_frame::Audio;

pub fn model(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/models")
        .join(name);
    if path.is_file() {
        Some(path)
    } else {
        eprintln!("SKIPPED: {name} not in vendor/models (run scripts/fetch-models.sh)");
        None
    }
}

pub fn say(text: &str) -> Option<Vec<f32>> {
    if !cfg!(target_os = "macos") {
        eprintln!("SKIPPED: `say` is macOS only");
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let wav = dir.path().join("speech.wav");
    let status = Command::new("say")
        .args(["-o"])
        .arg(&wav)
        .args(["--data-format=LEI16@16000", text])
        .status()
        .ok()?;
    if !status.success() {
        eprintln!("SKIPPED: `say` failed");
        return None;
    }
    let bytes = std::fs::read(&wav).ok()?;
    parse_wav_i16(&bytes)
}

pub fn parse_wav_i16(bytes: &[u8]) -> Option<Vec<f32>> {
    let mut pos = 12;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        if id == b"data" {
            let end = (pos + 8 + size).min(bytes.len());
            return Some(
                bytes[pos + 8..end]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0)
                    .collect(),
            );
        }
        pos += 8 + size + (size & 1);
    }
    None
}

pub fn audio16(samples: Vec<f32>) -> Audio {
    Audio::from_interleaved(16_000, 1, samples).expect("audio")
}

pub fn noise(n: usize, amp: f32) -> Vec<f32> {
    let mut x: u32 = 12345;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x as f32 / u32::MAX as f32 * 2.0 - 1.0) * amp
        })
        .collect()
}
