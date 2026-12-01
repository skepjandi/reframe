//! The sound pack: short effects and loopable music beds, synthesized from oscillators and
//! deterministic noise (a fixed xorshift seed — no clock, no random source) and written as
//! 44.1 kHz mono 16-bit PCM WAV.
//!
//! The beds loop cleanly: every pitched voice completes a whole number of cycles over the
//! loop, and noise textures index one noise block of exactly the loop length, so the last
//! sample continues into the first without a seam.

pub const RATE: u32 = 44_100;

pub struct Sound {
    pub key: &'static str,
    pub name: &'static str,
    pub render: fn() -> Vec<f32>,
}

/// Deterministic white noise in -1..1 from a fixed seed.
struct Noise(u64);

impl Noise {
    fn new(seed: u64) -> Noise {
        Noise(seed | 1)
    }

    fn next(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x as f64 / u64::MAX as f64) * 2.0 - 1.0
    }
}

/// One-pole low-pass with the given 0..1 cutoff; stateful so sweeps are continuous.
struct LowPass {
    y: f64,
}

impl LowPass {
    fn new() -> LowPass {
        LowPass { y: 0.0 }
    }

    fn step(&mut self, x: f64, cutoff: f64) -> f64 {
        let a = 1.0 - (-1.0 / (1.0 + cutoff * 64.0)).exp();
        self.y += a * (x - self.y);
        self.y
    }
}

fn sine(phase: f64) -> f64 {
    (phase * std::f64::consts::TAU).sin()
}

/// `f` at time `t` seconds, fading out with time constant `tau` after `attack`.
fn decay(t: f64, tau: f64) -> f64 {
    (-t / tau).exp()
}

fn samples(seconds: f64) -> usize {
    (seconds * RATE as f64).round() as usize
}

/// Scales `buf` so its peak reaches `peak`, in place.
fn normalize(buf: &mut [f32], peak: f32) {
    let max = buf.iter().fold(0.0f32, |m, s| m.max(s.abs())).max(1e-9);
    let gain = peak / max;
    for s in buf {
        *s = (*s * gain).clamp(-1.0, 1.0);
    }
}

// ------------------------------------------------------------ effects

fn click() -> Vec<f32> {
    let n = samples(0.04);
    let mut out = vec![0.0f32; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let body = sine(1900.0 * t) + 0.35 * sine(3800.0 * t);
        *slot = (body * decay(t, 0.006)) as f32;
    }
    normalize(&mut out, 0.9);
    out
}

fn pop() -> Vec<f32> {
    let n = samples(0.09);
    let mut out = vec![0.0f32; n];
    let mut phase = 0.0;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let hz = 640.0 * (-t * 26.0).exp() + 120.0;
        phase += hz / RATE as f64;
        *slot = (sine(phase) * decay(t, 0.02)) as f32;
    }
    normalize(&mut out, 0.9);
    out
}

fn whoosh() -> Vec<f32> {
    let n = samples(0.7);
    let mut out = vec![0.0f32; n];
    let mut noise = Noise::new(0x574F_4F53);
    let mut lp = LowPass::new();
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / n as f64;
        // The filter opens through the middle and closes again; the amplitude is a bell.
        let cutoff = 0.12 + 0.7 * (t * std::f64::consts::PI).sin();
        let filtered = lp.step(noise.next(), cutoff);
        let env = (t * std::f64::consts::PI).sin().powi(2);
        *slot = (filtered * env) as f32;
    }
    normalize(&mut out, 0.85);
    out
}

fn riser() -> Vec<f32> {
    let n = samples(1.6);
    let mut out = vec![0.0f32; n];
    let mut noise = Noise::new(0x5249_5345);
    let mut lp = LowPass::new();
    let mut phase = 0.0;
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / n as f64;
        let hz = 70.0 + 900.0 * t * t;
        phase += hz / RATE as f64;
        let saw = 2.0 * (phase.fract() - 0.5);
        let tone = sine(phase) * 0.4 + saw * 0.1;
        let airy = lp.step(noise.next(), t * 0.9) * t;
        let env = if t < 0.97 { t * t } else { (1.0 - t) / 0.03 };
        *slot = ((tone + airy) * env) as f32;
    }
    normalize(&mut out, 0.8);
    out
}

fn impact() -> Vec<f32> {
    let n = samples(0.6);
    let mut out = vec![0.0f32; n];
    let mut noise = Noise::new(0x494D_5041);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let hz = 110.0 * (-t * 18.0).exp() + 40.0;
        let thump = sine(hz * t) * decay(t, 0.09);
        let crack = noise.next() * decay(t, 0.02) * 0.8;
        *slot = (thump + crack) as f32;
    }
    normalize(&mut out, 0.95);
    out
}

fn ding() -> Vec<f32> {
    let n = samples(0.9);
    let mut out = vec![0.0f32; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE as f64;
        let strike = 1568.0; // G6
        let body =
            sine(strike * t) + 0.32 * sine(strike * 2.76 * t) + 0.12 * sine(strike * 5.4 * t);
        let attack = (t / 0.002).min(1.0);
        *slot = (body * decay(t, 0.22) * attack) as f32;
    }
    normalize(&mut out, 0.85);
    out
}

pub fn sfx() -> &'static [Sound] {
    &[
        Sound {
            key: "click",
            name: "Click",
            render: click,
        },
        Sound {
            key: "pop",
            name: "Pop",
            render: pop,
        },
        Sound {
            key: "whoosh",
            name: "Whoosh",
            render: whoosh,
        },
        Sound {
            key: "riser",
            name: "Riser",
            render: riser,
        },
        Sound {
            key: "impact",
            name: "Impact",
            render: impact,
        },
        Sound {
            key: "ding",
            name: "Ding",
            render: ding,
        },
    ]
}

// ------------------------------------------------------------ beds

/// Loop length in samples; every bed voice is periodic over exactly this.
pub const LOOP: usize = RATE as usize * 6;

/// A loop-sized noise block: reading it with `% LOOP` is exactly periodic.
fn noise_block(seed: u64) -> Vec<f64> {
    let mut noise = Noise::new(seed);
    (0..LOOP).map(|_| noise.next()).collect()
}

/// A sine that completes `cycles` whole cycles over the loop.
fn loop_tone(i: usize, cycles: f64, partial: f64, partial_ratio: f64) -> f64 {
    let phase = cycles * i as f64 / LOOP as f64;
    sine(phase) + partial * sine(phase * partial_ratio)
}

/// Slow tremolo, `cycles` whole cycles over the loop.
fn tremolo(i: usize, cycles: f64, depth: f64) -> f64 {
    1.0 - depth * 0.5 * (1.0 - (2.0 * std::f64::consts::PI * cycles * i as f64 / LOOP as f64).cos())
}

/// Raised-cosine window from `start` to `end` in samples.
fn gate(i: usize, start: usize, end: usize, fade: usize) -> f64 {
    if i < start || i >= end {
        return 0.0;
    }
    let into = (i - start) as f64;
    let left = end - 1 - i;
    (into.min(left as f64).min(fade as f64) / fade as f64).clamp(0.0, 1.0)
        * (std::f64::consts::PI / 2.0).sin()
}

fn calm_bed() -> Vec<f32> {
    // A C-major-add-9 pad: C3, G3, E4, D4 (whole cycles over the loop) with airy noise swells.
    let airy = noise_block(0x4341_4C4D);
    let mut out = vec![0.0f32; LOOP];
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / LOOP as f64;
        let mut v = 0.0;
        v += loop_tone(i, 785.0, 0.18, 2.0) * tremolo(i, 3.0, 0.35);
        v += loop_tone(i, 1176.0, 0.15, 2.0) * tremolo(i, 4.0, 0.3);
        v += loop_tone(i, 1978.0, 0.12, 2.0) * tremolo(i, 5.0, 0.3);
        v += loop_tone(i, 1762.0, 0.12, 2.0) * tremolo(i, 2.0, 0.25);
        v *= 0.25;
        let swell = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * t).cos();
        v += airy[i] * 0.05 * (0.3 + 0.7 * swell);
        *slot = v as f32;
    }
    normalize(&mut out, 0.55);
    out
}

fn pulse_bed() -> Vec<f32> {
    // 100 BPM at 6 s a loop: a kick every beat, hats on the off-beats, a two-beat bass line.
    let hats = noise_block(0x5055_4C53);
    let beat = RATE as usize * 3 / 5; // 0.6 s
    let mut out = vec![0.0f32; LOOP];
    for b in 0..10 {
        let start = b * beat;
        for (i, slot) in out
            .iter_mut()
            .enumerate()
            .skip(start)
            .take(beat.min(LOOP - start))
        {
            let t = (i - start) as f64 / RATE as f64;
            let hz = 110.0 * (-t * 30.0).exp() + 42.0;
            let kick = sine(hz * t) * decay(t, 0.07);
            let off = (i - start) as f64 - beat as f64 / 2.0;
            let hat = if (0.0..0.05).contains(&off) {
                hats[i] * (1.0 - off / 0.05) * 0.5
            } else {
                0.0
            };
            *slot += (kick + hat) as f32;
        }
    }
    // The bass follows A2, A2, F2, G2, A2 over five two-beat bars.
    let roots = [660.0, 660.0, 524.0, 588.0, 660.0];
    for (bar, root) in roots.iter().enumerate() {
        let start = bar * 2 * beat;
        let end = (start + 2 * beat - beat / 3).min(LOOP - 1);
        for (i, slot) in out.iter_mut().enumerate().take(end).skip(start) {
            let v = loop_tone(i, *root, 0.3, 3.0) * gate(i, start, end, RATE as usize / 100);
            *slot += (v * 0.35) as f32;
        }
    }
    normalize(&mut out, 0.7);
    out
}

fn bright_bed() -> Vec<f32> {
    // A plucked arpeggio (C5, E5, G5, B4) over a soft pad, twelve notes a loop.
    let pad = noise_block(0x4252_4947);
    let notes = [3139.0, 3956.0, 4704.0, 2963.0];
    let step = LOOP / 12;
    let mut out = vec![0.0f32; LOOP];
    for n in 0..12 {
        let start = n * step;
        let end = (start + step).min(LOOP - 1);
        let cycles = notes[n % notes.len()];
        for (i, slot) in out.iter_mut().enumerate().take(end).skip(start) {
            let t = (i - start) as f64 / RATE as f64;
            let pluck = loop_tone(i, cycles, 0.2, 2.0) * decay(t, 0.16) * gate(i, start, end, 200);
            *slot += (pluck * 0.4) as f32;
        }
    }
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / LOOP as f64;
        let v = loop_tone(i, 785.0, 0.1, 2.0)
            * 0.2
            * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * t).cos());
        *slot += (v + pad[i] * 0.02) as f32;
    }
    normalize(&mut out, 0.65);
    out
}

pub fn beds() -> &'static [Sound] {
    &[
        Sound {
            key: "calm-bed",
            name: "Calm bed",
            render: calm_bed,
        },
        Sound {
            key: "pulse-bed",
            name: "Pulse bed",
            render: pulse_bed,
        },
        Sound {
            key: "bright-bed",
            name: "Bright bed",
            render: bright_bed,
        },
    ]
}

// ------------------------------------------------------------ WAV writing

/// 16-bit mono PCM WAV bytes for `samples`.
pub fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes()); // byte rate
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let scaled = (s.clamp(-1.0, 1.0) as f64 * 32767.0).round();
        out.extend_from_slice(&(scaled as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beds_loop_without_a_seam() {
        // The loop's periodic by construction: the seam sample continues the first voice's
        // cycle, so the last and first samples are close in value and neither is an edge.
        for bed in beds() {
            let buf = (bed.render)();
            assert_eq!(buf.len(), LOOP, "{} is not one loop long", bed.key);
            let first = buf[0] as f64;
            let last = buf[LOOP - 1] as f64;
            assert!(
                (first - last).abs() < 0.05,
                "{} has a seam: first {first}, last {last}",
                bed.key
            );
            assert!(buf.iter().any(|s| s.abs() > 0.2), "{} is silent", bed.key);
        }
    }

    #[test]
    fn effects_are_short_and_audible() {
        for sound in sfx() {
            let buf = (sound.render)();
            assert!(buf.len() > 100, "{} is empty", sound.key);
            assert!(
                buf.len() < RATE as usize * 2,
                "{} is too long for an effect",
                sound.key
            );
            assert!(
                buf.iter().any(|s| s.abs() > 0.5),
                "{} never rises above half volume",
                sound.key
            );
        }
    }

    #[test]
    fn wav_headers_describe_their_data() {
        for sound in sfx().iter().chain(beds()) {
            let buf = (sound.render)();
            let bytes = wav_bytes(&buf);
            assert_eq!(&bytes[0..4], b"RIFF", "{}", sound.key);
            assert_eq!(&bytes[8..12], b"WAVE", "{}", sound.key);
            let declared =
                u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize;
            assert_eq!(declared, buf.len() * 2, "{} data size", sound.key);
        }
    }

    #[test]
    fn the_pack_stays_inside_the_audio_budget() {
        let total: usize = sfx()
            .iter()
            .chain(beds())
            .map(|s| (s.render)().len() * 2 + 44)
            .sum();
        assert!(
            total <= super::super::AUDIO_BUDGET_BYTES as usize,
            "audio pack is {total} bytes"
        );
    }
}
