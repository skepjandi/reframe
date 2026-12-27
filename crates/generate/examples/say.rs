//! Speaks: `say <kokoro-v1_0.pth> <voice.bin> <out.wav> <text>`.

use std::error::Error;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use reframe_generate::speech::{RATE, Speaker};

fn main() -> Result<(), Box<dyn Error>> {
    let mut words = std::env::args().skip(1);
    let mut next = || words.next().ok_or("an argument is missing");
    let (model, voice) = (PathBuf::from(next()?), PathBuf::from(next()?));
    let (out, text) = (PathBuf::from(next()?), next()?);
    let start = Instant::now();
    let speaker = Speaker::load(&model)?;
    let loaded = start.elapsed();
    let samples = speaker.say(&text, &voice, 1.0, &mut |_| true)?;
    let bytes = u32::try_from(samples.len() * 2)?;
    let mut file = std::io::BufWriter::new(std::fs::File::create(out)?);
    file.write_all(b"RIFF")?;
    file.write_all(&(bytes + 36).to_le_bytes())?;
    file.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x01\0")?;
    file.write_all(&RATE.to_le_bytes())?;
    file.write_all(&(RATE * 2).to_le_bytes())?;
    file.write_all(b"\x02\0\x10\0data")?;
    file.write_all(&bytes.to_le_bytes())?;
    for sample in &samples {
        #[expect(clippy::cast_possible_truncation)]
        file.write_all(&((sample * 32767.0) as i16).to_le_bytes())?;
    }
    println!(
        "{:.1} s of sound, {:.1} s to load, {:.1} s in all",
        samples.len() as f32 / RATE as f32,
        loaded.as_secs_f32(),
        start.elapsed().as_secs_f32()
    );
    Ok(())
}
