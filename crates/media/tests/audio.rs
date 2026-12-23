#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;
use common::*;
use reframe_core::time::{TICKS_PER_SECOND, Ticks};
use reframe_frame::Audio;
use reframe_media::*;
use std::f32::consts::TAU;

fn secs(s: f64) -> Ticks {
    Ticks((s * TICKS_PER_SECOND as f64).round() as i64)
}

fn write_audio(
    dir: &std::path::Path,
    name: &str,
    format: AudioFormat,
    rate: u32,
    channels: u16,
    seconds: f64,
) -> std::path::PathBuf {
    let path = dir.join(name);
    let frames = (seconds * f64::from(rate)).round() as usize;
    export_audio(
        &path,
        &sine(rate, channels, frames, 440.0, 0.5),
        &AudioFileSettings::new(format, rate, channels),
    )
    .unwrap();
    path
}

/// An AIFF file: big-endian 16-bit PCM behind a FORM header with the rate as an 80-bit float.
#[test]
fn aiff_sound_decodes() {
    let samples: Vec<i16> = (0..8000)
        .map(|n| if n % 40 < 20 { 8192 } else { -8192 })
        .collect();
    let mut data = vec![0u8; 8];
    data.extend(samples.iter().flat_map(|s| s.to_be_bytes()));
    let mut comm = Vec::new();
    comm.extend(1u16.to_be_bytes());
    comm.extend((samples.len() as u32).to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    comm.extend([0x40, 0x0B, 0xFA, 0, 0, 0, 0, 0, 0, 0]); // 8000 Hz
    let mut body = b"AIFF".to_vec();
    for (id, chunk) in [(b"COMM", &comm), (b"SSND", &data)] {
        body.extend(id);
        body.extend((chunk.len() as u32).to_be_bytes());
        body.extend(chunk);
    }
    let mut file = b"FORM".to_vec();
    file.extend((body.len() as u32).to_be_bytes());
    file.extend(body);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.aiff");
    std::fs::write(&path, file).unwrap();
    let info = probe(&path).unwrap();
    assert_eq!(info.audio.unwrap().sample_rate, 8000);
    let audio = decode_audio(&path, Ticks::ZERO..secs(1.0), 8000, 1).unwrap();
    assert_eq!(audio.frames(), 8000);
    assert!((audio.samples()[5] - 0.25).abs() < 1e-3 && (audio.samples()[25] + 0.25).abs() < 1e-3);
}

fn quantised(v: f32) -> f32 {
    (v * 32768.0).round().clamp(-32768.0, 32767.0) / 32768.0
}

fn rms_error(audio: &Audio, rate: u32, start_sample: usize, channel: usize, margin: usize) -> f64 {
    let channels = usize::from(audio.channels());
    let mut sum = 0.0f64;
    let mut count = 0.0;
    for n in margin..audio.frames().saturating_sub(margin) {
        let expected = 0.5 * (TAU * 440.0 * (start_sample + n) as f32 / rate as f32).sin();
        let d = f64::from(audio.samples()[n * channels + channel] - expected);
        sum += d * d;
        count += 1.0;
    }
    (sum / count).sqrt()
}

#[test]
fn pcm_decodes_sample_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 2, 1.0);
    let whole = decode_audio(&path, Ticks(0)..secs(1.0), 48_000, 2).unwrap();
    assert_eq!(
        (whole.sample_rate(), whole.channels(), whole.frames()),
        (48_000, 2, 48_000)
    );
    let reference = sine(48_000, 2, 48_000, 440.0, 0.5);
    for (a, b) in whole.samples().iter().zip(reference.samples()) {
        assert_eq!(
            *a,
            quantised(*b),
            "16-bit PCM must round-trip to the same quantised value"
        );
    }
}

#[test]
fn ranges_have_exact_sample_counts_and_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 2, 2.0);
    let whole = decode_audio(&path, Ticks(0)..secs(2.0), 48_000, 2).unwrap();
    for (from, to) in [
        (0.0, 0.5),
        (0.1234, 0.5),
        (1.0, 1.0001),
        (0.75, 1.9999),
        (0.0, 2.0),
        (1.5, 1.5),
    ] {
        let range = secs(from)..secs(to);
        let want_start = range.start.to_samples_floor(48_000).unwrap();
        let want_end = range.end.to_samples_floor(48_000).unwrap();
        let part = decode_audio(&path, range, 48_000, 2).unwrap();
        assert_eq!(part.frames() as i64, want_end - want_start, "{from}..{to}");
        let offset = want_start as usize * 2;
        assert_eq!(
            part.samples(),
            &whole.samples()[offset..offset + part.samples().len()],
            "{from}..{to} content"
        );
    }
}

#[test]
fn ranges_past_the_end_are_padded_with_silence() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 1, 1.0);
    let audio = decode_audio(&path, secs(0.5)..secs(1.5), 48_000, 1).unwrap();
    assert_eq!(audio.frames(), 48_000);
    assert!(audio.samples()[..24_000].iter().any(|s| s.abs() > 0.1));
    assert!(
        audio.samples()[24_100..].iter().all(|s| *s == 0.0),
        "the part after the file is silent"
    );
    let beyond = decode_audio(&path, secs(5.0)..secs(5.5), 48_000, 1).unwrap();
    assert_eq!(beyond.frames(), 24_000);
    assert!(beyond.samples().iter().all(|s| *s == 0.0));
}

#[test]
fn resampling_keeps_length_and_phase() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 2, 2.0);
    for rate in [44_100u32, 22_050, 96_000, 16_000, 8000] {
        let range = secs(0.25)..secs(1.25);
        let audio = decode_audio(&path, range.clone(), rate, 2).unwrap();
        let start = range.start.to_samples_floor(rate).unwrap();
        assert_eq!(
            audio.frames() as i64,
            range.end.to_samples_floor(rate).unwrap() - start,
            "{rate}"
        );
        // Compare with the analytic tone, away from the edges where the filter ramps.
        for channel in 0..2 {
            let error = rms_error(
                &audio,
                rate,
                start as usize,
                channel,
                400.min(audio.frames() / 4),
            );
            // A one-sample timing error would be about 0.03 for 44.1 kHz and larger below it.
            assert!(
                error < 0.01,
                "{rate} Hz channel {channel}: rms error {error}"
            );
        }
    }
}

#[test]
fn channel_counts_are_converted() {
    let dir = tempfile::tempdir().unwrap();
    let stereo = write_audio(dir.path(), "s.wav", AudioFormat::Wav, 48_000, 2, 1.0);
    let mono = write_audio(dir.path(), "m.wav", AudioFormat::Wav, 48_000, 1, 1.0);
    let down = decode_audio(&stereo, Ticks(0)..secs(0.5), 48_000, 1).unwrap();
    assert_eq!((down.channels(), down.frames()), (1, 24_000));
    assert!(
        rms_error(&down, 48_000, 0, 0, 0) < 0.002,
        "identical channels mix to the same tone"
    );
    let up = decode_audio(&mono, Ticks(0)..secs(0.5), 48_000, 2).unwrap();
    assert_eq!((up.channels(), up.frames()), (2, 24_000));
    for frame in up.samples().chunks(2) {
        assert!(
            (frame[0] - frame[1]).abs() < 1e-6,
            "mono is duplicated to both channels"
        );
    }
    let surround = decode_audio(&mono, Ticks(0)..secs(0.1), 48_000, 6).unwrap();
    assert_eq!((surround.channels(), surround.frames()), (6, 4800));
}

#[test]
fn seeking_into_lossy_and_lossless_files_matches_a_full_decode() {
    let dir = tempfile::tempdir().unwrap();
    for (format, name, exact) in [
        (AudioFormat::Flac, "a.flac", true),
        (AudioFormat::Mp3, "a.mp3", false),
        (AudioFormat::M4a, "a.m4a", false),
        (AudioFormat::Ogg, "a.ogg", false),
    ] {
        let path = write_audio(dir.path(), name, format, 48_000, 2, 3.0);
        let mut decoder = AudioDecoder::open(&path).unwrap();
        let whole = decoder.decode(Ticks(0)..secs(3.0), 48_000, 2).unwrap();
        assert_eq!(whole.frames(), 144_000, "{name}");
        let part = decoder.decode(secs(2.0)..secs(2.5), 48_000, 2).unwrap();
        assert_eq!(part.frames(), 24_000, "{name}");
        let reference = &whole.samples()[96_000 * 2..120_000 * 2];
        let worst = part
            .samples()
            .iter()
            .zip(reference)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        if exact {
            assert_eq!(worst, 0.0, "{name}: lossless seek must be sample exact");
        } else {
            assert!(worst < 0.05, "{name}: seeked decode differs by {worst}");
        }
        // The same decoder can seek backwards afterwards.
        let again = decoder.decode(secs(0.5)..secs(0.6), 48_000, 2).unwrap();
        assert_eq!(again.frames(), 4800, "{name}");
    }
}

#[test]
fn lossy_codecs_keep_the_tone() {
    let dir = tempfile::tempdir().unwrap();
    for (format, name) in [
        (AudioFormat::Mp3, "a.mp3"),
        (AudioFormat::M4a, "a.m4a"),
        (AudioFormat::Ogg, "a.ogg"),
    ] {
        let path = write_audio(dir.path(), name, format, 48_000, 2, 2.0);
        let audio = decode_audio(&path, secs(0.5)..secs(1.5), 48_000, 2).unwrap();
        // A lossy codec delays the signal by its frame latency; correlate over a small window of
        // lags to find the tone and check that its amplitude survived.
        let mut best = f64::MAX;
        for lag in (0..2400i64).step_by(2) {
            let mut sum = 0.0f64;
            let mut count = 0.0;
            for n in 4800..9600usize {
                let expected =
                    0.5 * (TAU * 440.0 * (n as i64 + 24_000 - lag) as f32 / 48_000.0).sin();
                let d = f64::from(audio.samples()[n * 2] - expected);
                sum += d * d;
                count += 1.0;
            }
            best = best.min((sum / count).sqrt());
        }
        assert!(best < 0.05, "{name}: best rms error {best}");
    }
}

#[test]
fn audio_in_video_files_decodes_and_agrees_with_the_video_length() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, container, audio, name) in [
        (VideoCodec::H264, Container::Mp4, AudioCodec::Aac, "a.mp4"),
        (VideoCodec::Vp9, Container::Webm, AudioCodec::Opus, "b.webm"),
        (VideoCodec::Ffv1, Container::Mkv, AudioCodec::Flac, "c.mkv"),
    ] {
        let path = dir.path().join(name);
        let mut f = VideoFixture::new(&path, codec, container);
        f.frames = 60;
        f.audio = Some((audio, 48_000, 2));
        f.write();
        let probe = probe(&path).unwrap();
        let decoded = decode_audio(&path, Ticks(0)..probe.duration, 48_000, 2).unwrap();
        assert_close(
            decoded.duration_secs(),
            probe.duration.as_secs_f64(),
            1e-4,
            name,
        );
        let energy: f32 =
            decoded.samples().iter().map(|s| s * s).sum::<f32>() / decoded.samples().len() as f32;
        assert!(
            energy > 0.05,
            "{name}: the tone is audible, energy {energy}"
        );
    }
}

#[test]
fn argument_errors_are_typed() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 2, 1.0);
    let ok = Ticks(0)..secs(0.1);
    for channels in [0u16, 9, 100] {
        assert!(
            matches!(
                decode_audio(&path, ok.clone(), 48_000, channels),
                Err(MediaError::InvalidArgument(_))
            ),
            "{channels}"
        );
    }
    for rate in [0u32, 100, 7999, 384_001, u32::MAX] {
        assert!(
            matches!(
                decode_audio(&path, ok.clone(), rate, 2),
                Err(MediaError::InvalidArgument(_))
            ),
            "{rate}"
        );
    }
    assert!(matches!(
        decode_audio(&path, Ticks(-1)..secs(0.1), 48_000, 2),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(matches!(
        decode_audio(&path, secs(0.2)..secs(0.1), 48_000, 2),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(
        matches!(
            decode_audio(&path, ok.clone(), 44_101, 2),
            Err(MediaError::Time(_))
        ),
        "inexact sample rates are refused"
    );
    assert!(matches!(
        decode_audio(&path, Ticks(0)..Ticks(i64::MAX), 48_000, 2),
        Err(MediaError::TooLarge(..))
    ));
    let empty = decode_audio(&path, secs(0.3)..secs(0.3), 48_000, 2).unwrap();
    assert_eq!(empty.frames(), 0);
}

#[test]
fn files_without_audio_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("silent.mkv");
    let mut f = VideoFixture::new(&path, VideoCodec::Ffv1, Container::Mkv);
    f.frames = 3;
    f.write();
    assert!(matches!(
        AudioDecoder::open(&path),
        Err(MediaError::NoAudio(_))
    ));
    assert!(matches!(
        waveform_peaks(&path, 10),
        Err(MediaError::NoAudio(_))
    ));
}

#[test]
fn waveform_of_a_sine_reaches_its_amplitude_in_every_bucket() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 2, 2.0);
    for buckets in [1usize, 7, 50, 100] {
        let peaks = waveform_peaks(&path, buckets).unwrap();
        assert_eq!(peaks.len(), buckets);
        for (i, p) in peaks.iter().enumerate() {
            assert!(p.min <= p.max, "bucket {i}");
            assert_close(f64::from(p.max), 0.5, 0.02, "max");
            assert_close(f64::from(p.min), -0.5, 0.02, "min");
        }
    }
}

#[test]
fn waveform_follows_the_loudness_over_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ramp.wav");
    // Four seconds: silence, quiet, loud, silence.
    let mut samples = Vec::new();
    for second in 0..4u32 {
        let amplitude = [0.0, 0.1, 0.8, 0.0][second as usize];
        for n in 0..8000 {
            samples.push(amplitude * (TAU * 100.0 * n as f32 / 8000.0).sin());
        }
    }
    let audio = Audio::from_interleaved(8000, 1, samples).unwrap();
    export_audio(
        &path,
        &audio,
        &AudioFileSettings::new(AudioFormat::Wav, 8000, 1),
    )
    .unwrap();
    let peaks = waveform_peaks(&path, 4).unwrap();
    let max: Vec<f32> = peaks.iter().map(|p| p.max).collect();
    assert!(max[0] < 0.01 && max[3] < 0.01, "{max:?}");
    assert_close(f64::from(max[1]), 0.1, 0.01, "quiet second");
    assert_close(f64::from(max[2]), 0.8, 0.01, "loud second");
}

#[test]
fn waveform_edge_cases() {
    let dir = tempfile::tempdir().unwrap();
    // Fewer samples than buckets: every bucket still has a value.
    let path = dir.path().join("short.wav");
    let audio = Audio::from_interleaved(8000, 1, vec![0.25, -0.25, 0.5]).unwrap();
    export_audio(
        &path,
        &audio,
        &AudioFileSettings::new(AudioFormat::Wav, 8000, 1),
    )
    .unwrap();
    let peaks = waveform_peaks(&path, 10).unwrap();
    assert_eq!(peaks.len(), 10);
    assert!(peaks.iter().all(|p| p.min <= p.max));
    assert_close(
        f64::from(peaks.iter().map(|p| p.max).fold(f32::MIN, f32::max)),
        0.5,
        0.001,
        "loudest",
    );
    assert!(matches!(
        waveform_peaks(&path, 0),
        Err(MediaError::InvalidArgument(_))
    ));
    assert!(matches!(
        waveform_peaks(&path, MAX_WAVEFORM_BUCKETS + 1),
        Err(MediaError::InvalidArgument(_))
    ));
    // Digital silence gives flat zeros.
    let quiet = dir.path().join("quiet.wav");
    export_audio(
        &quiet,
        &Audio::silence(8000, 1, 8000).unwrap(),
        &AudioFileSettings::new(AudioFormat::Wav, 8000, 1),
    )
    .unwrap();
    assert!(
        waveform_peaks(&quiet, 5)
            .unwrap()
            .iter()
            .all(|p| p.min == 0.0 && p.max == 0.0)
    );
}

#[test]
fn waveform_can_be_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.wav", AudioFormat::Wav, 48_000, 1, 1.0);
    let token = CancelToken::new();
    token.cancel();
    assert!(matches!(
        waveform_peaks_cancellable(&path, 50, &token),
        Err(MediaError::Cancelled)
    ));
    assert!(waveform_peaks_cancellable(&path, 50, &CancelToken::new()).is_ok());
}

#[test]
fn flac_round_trips_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.flac");
    let mut samples = Vec::new();
    let mut state = 12345u32;
    for _ in 0..20_000 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        samples.push(((state >> 8) as f32 / (1 << 24) as f32) * 1.8 - 0.9);
    }
    let source = Audio::from_interleaved(44_100, 2, samples).unwrap();
    export_audio(
        &path,
        &source,
        &AudioFileSettings::new(AudioFormat::Flac, 44_100, 2),
    )
    .unwrap();
    let range = Ticks(0)..Ticks::from_samples(44_100, 10_000).unwrap();
    let back = decode_audio(&path, range, 44_100, 2).unwrap();
    assert_eq!(back.frames(), 10_000);
    for (a, b) in back.samples().iter().zip(source.samples()) {
        assert_eq!(*a, quantised(*b));
    }
}

#[test]
fn the_decoder_reports_its_stream() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_audio(dir.path(), "a.flac", AudioFormat::Flac, 44_100, 2, 1.0);
    let decoder = AudioDecoder::open(&path).unwrap();
    let info = decoder.info();
    assert_eq!(
        (info.sample_rate, info.channels, info.codec.as_str()),
        (44_100, 2, "flac")
    );
}
