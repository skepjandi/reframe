//! whisper.cpp through `whisper-rs` (feature `whisper`).

use std::path::Path;
use std::sync::Mutex;

use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperVadContext,
    WhisperVadContextParams,
};

use crate::error::{NeuralError, Result};
use crate::transcribe::{
    RawToken, Segment, TranscribeOptions, Transcriber, centis_to_ticks, words_from_tokens,
};
use crate::vad::VoiceActivity;

/// Segments whose no-speech probability exceeds this are dropped as hallucinations.
const NO_SPEECH_DROP: f32 = 0.6;
/// Whisper cannot run on less audio than this (1 s, as whisper.cpp itself requires).
const MIN_SAMPLES: usize = 16_000;

/// The desktop builds of ggml use these instructions without asking (`GGML_NATIVE` in `.cargo/config.toml`), so an
/// older processor has to be turned away before a model is loaded.
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
))]
fn check_processor() -> Result<()> {
    let supported = is_x86_feature_detected!("avx2")
        && is_x86_feature_detected!("fma")
        && is_x86_feature_detected!("f16c")
        && is_x86_feature_detected!("bmi2");
    if supported {
        Ok(())
    } else {
        Err(NeuralError::Processor)
    }
}

#[cfg(not(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "macos", target_os = "windows")
)))]
fn check_processor() -> Result<()> {
    Ok(())
}

/// A loaded ggml Whisper model.
pub struct WhisperTranscriber {
    ctx: WhisperContext,
}

impl std::fmt::Debug for WhisperTranscriber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WhisperTranscriber").finish_non_exhaustive()
    }
}

impl WhisperTranscriber {
    /// Loads a ggml model (`ggml-tiny-q5_1.bin`, ...) from disk, on CPU unless the build enables a GPU backend.
    pub fn load(path: impl AsRef<Path>) -> Result<WhisperTranscriber> {
        check_processor()?;
        let path = path.as_ref();
        let path_str = path
            .to_str()
            .ok_or_else(|| NeuralError::InvalidInput("model path is not UTF-8".into()))?;
        let ctx = WhisperContext::new_with_params(path_str, WhisperContextParameters::default())
            .map_err(NeuralError::runtime)?;
        Ok(WhisperTranscriber { ctx })
    }

    fn padded(mono_16k: &[f32]) -> Result<Vec<f32>> {
        if mono_16k.iter().any(|s| !s.is_finite()) {
            return Err(NeuralError::InvalidInput(
                "audio contains NaN or infinity".into(),
            ));
        }
        let mut data = mono_16k.to_vec();
        if data.len() < MIN_SAMPLES {
            data.resize(MIN_SAMPLES, 0.0);
        }
        Ok(data)
    }
}

impl Transcriber for WhisperTranscriber {
    fn transcribe(&self, mono_16k: &[f32], opts: &TranscribeOptions) -> Result<Vec<Segment>> {
        if mono_16k.is_empty() {
            return Ok(Vec::new());
        }
        if opts.threads == 0 || opts.threads > 256 {
            return Err(NeuralError::InvalidInput("threads must be 1..=256".into()));
        }
        let data = WhisperTranscriber::padded(mono_16k)?;
        let language = match &opts.language {
            Some(code) => Some(code.clone()),
            None => Some(self.detect_language(mono_16k)?),
        };
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(language.as_deref());
        params.set_n_threads(opts.threads as i32);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_token_timestamps(opts.word_timestamps);
        params.set_no_context(true);
        let mut state = self.ctx.create_state().map_err(NeuralError::runtime)?;
        state.full(params, &data).map_err(NeuralError::runtime)?;
        let eot = self.ctx.token_eot();
        let mut out = Vec::new();
        for seg in state.as_iter() {
            if seg.no_speech_probability() > NO_SPEECH_DROP {
                continue;
            }
            let text = seg
                .to_str_lossy()
                .map_err(NeuralError::runtime)?
                .trim()
                .to_owned();
            let start = centis_to_ticks(seg.start_timestamp());
            let end = centis_to_ticks(seg.end_timestamp()).max(start);
            let words = if opts.word_timestamps {
                let mut raw = Vec::new();
                for i in 0..seg.n_tokens() {
                    let Some(tok) = seg.get_token(i) else {
                        continue;
                    };
                    if tok.token_id() >= eot {
                        continue;
                    }
                    let data = tok.token_data();
                    raw.push(RawToken {
                        text: tok
                            .to_str_lossy()
                            .map_err(NeuralError::runtime)?
                            .into_owned(),
                        t0: data.t0,
                        t1: data.t1,
                    });
                }
                words_from_tokens(&raw, start, end)
            } else {
                Vec::new()
            };
            out.push(Segment {
                start,
                end,
                text,
                words,
            });
        }
        Ok(out)
    }

    fn detect_language(&self, mono_16k: &[f32]) -> Result<String> {
        let data = WhisperTranscriber::padded(mono_16k)?;
        let mut state = self.ctx.create_state().map_err(NeuralError::runtime)?;
        state.pcm_to_mel(&data, 1).map_err(NeuralError::runtime)?;
        let (id, _) = state.lang_detect(0, 1).map_err(NeuralError::runtime)?;
        whisper_rs::get_lang_str(id)
            .map(str::to_owned)
            .ok_or_else(|| NeuralError::ModelOutput(format!("unknown language id {id}")))
    }
}

/// Silero VAD (v6.2 ggml) through whisper.cpp's built-in VAD, 512-sample chunks at 16 kHz.
///
/// tract cannot load Silero's ONNX (its `If` branches fail shape analysis), so the model runs on
/// whisper.cpp's own ggml implementation, which is already linked for transcription.
pub struct SileroVad {
    ctx: Mutex<WhisperVadContext>,
}

impl std::fmt::Debug for SileroVad {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SileroVad").finish_non_exhaustive()
    }
}

impl SileroVad {
    /// Loads `ggml-silero-v6.2.0.bin` (CPU, one thread: the model is tiny).
    pub fn load(path: impl AsRef<Path>) -> Result<SileroVad> {
        check_processor()?;
        let path_str = path
            .as_ref()
            .to_str()
            .ok_or_else(|| NeuralError::InvalidInput("model path is not UTF-8".into()))?;
        let mut params = WhisperVadContextParams::new();
        params.set_n_threads(1);
        params.set_use_gpu(false);
        let ctx = WhisperVadContext::new(path_str, params).map_err(NeuralError::runtime)?;
        Ok(SileroVad {
            ctx: Mutex::new(ctx),
        })
    }
}

impl VoiceActivity for SileroVad {
    fn speech_probabilities(&self, mono_16k: &[f32]) -> Result<Vec<f32>> {
        if mono_16k.iter().any(|s| !s.is_finite()) {
            return Err(NeuralError::InvalidInput(
                "audio contains NaN or infinity".into(),
            ));
        }
        if mono_16k.is_empty() {
            return Ok(Vec::new());
        }
        let mut ctx = self
            .ctx
            .lock()
            .map_err(|_| NeuralError::Runtime("VAD context poisoned".into()))?;
        ctx.detect_speech(mono_16k).map_err(NeuralError::runtime)?;
        Ok(ctx
            .probabilities()
            .iter()
            .map(|p| p.clamp(0.0, 1.0))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn model(name: &str) -> Option<PathBuf> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../vendor/models")
            .join(name);
        if p.is_file() {
            Some(p)
        } else {
            eprintln!("SKIPPED: {name} not in vendor/models (run scripts/fetch-models.sh)");
            None
        }
    }

    #[test]
    fn loading_missing_or_garbage_models_fails_with_a_runtime_error() {
        let dir = tempfile::tempdir().expect("tmp");
        let garbage = dir.path().join("garbage.bin");
        std::fs::write(&garbage, vec![0x42_u8; 4096]).expect("write");
        for path in [
            dir.path().join("absent.bin"),
            garbage,
            dir.path().to_path_buf(),
        ] {
            assert!(
                matches!(
                    WhisperTranscriber::load(&path),
                    Err(NeuralError::Runtime(_))
                ),
                "{path:?}"
            );
            assert!(
                matches!(SileroVad::load(&path), Err(NeuralError::Runtime(_))),
                "{path:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_are_invalid_input() {
        use std::os::unix::ffi::OsStrExt;
        let p = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/\xff\xfe.bin"));
        assert!(matches!(
            WhisperTranscriber::load(p),
            Err(NeuralError::InvalidInput(_))
        ));
        assert!(matches!(
            SileroVad::load(p),
            Err(NeuralError::InvalidInput(_))
        ));
    }

    #[test]
    fn whisper_argument_errors_and_short_audio() {
        let Some(path) = model("ggml-tiny-q5_1.bin") else {
            return;
        };
        let w = WhisperTranscriber::load(path).expect("load");
        let opts = TranscribeOptions {
            language: Some("en".into()),
            ..TranscribeOptions::default()
        };
        assert!(w.transcribe(&[], &opts).expect("empty").is_empty());
        let zero = TranscribeOptions {
            threads: 0,
            ..opts.clone()
        };
        assert!(matches!(
            w.transcribe(&[0.0; 100], &zero),
            Err(NeuralError::InvalidInput(_))
        ));
        let many = TranscribeOptions {
            threads: 1000,
            ..opts.clone()
        };
        assert!(matches!(
            w.transcribe(&[0.0; 100], &many),
            Err(NeuralError::InvalidInput(_))
        ));
        assert!(matches!(
            w.transcribe(&[f32::NAN; 100], &opts),
            Err(NeuralError::InvalidInput(_))
        ));
        assert!(matches!(
            w.detect_language(&[f32::INFINITY; 100]),
            Err(NeuralError::InvalidInput(_))
        ));
        // Under one second is zero-padded internally instead of crashing whisper.cpp.
        assert!(w.transcribe(&[0.0; 1600], &opts).is_ok());
        assert!(w.detect_language(&[0.0; 1600]).is_ok());
        assert!(format!("{w:?}").contains("WhisperTranscriber"));
        // Auto language path.
        let auto = TranscribeOptions {
            language: None,
            word_timestamps: false,
            ..TranscribeOptions::default()
        };
        assert!(w.transcribe(&[0.0; 16_000], &auto).is_ok());
    }

    #[test]
    fn silero_edge_cases_and_probability_count() {
        let Some(path) = model("ggml-silero-v6.2.0.bin") else {
            return;
        };
        let vad = SileroVad::load(path).expect("load");
        assert!(vad.speech_probabilities(&[]).expect("empty").is_empty());
        assert!(matches!(
            vad.speech_probabilities(&[f32::NAN; 600]),
            Err(NeuralError::InvalidInput(_))
        ));
        let probs = vad.speech_probabilities(&vec![0.0; 16_000]).expect("probs");
        assert_eq!(probs.len(), 16_000_usize.div_ceil(512));
        assert!(probs.iter().all(|p| (0.0..=1.0).contains(p) && *p < 0.2));
        assert!(format!("{vad:?}").contains("SileroVad"));
        // Reusable across calls (state is reset per call).
        let again = vad.speech_probabilities(&vec![0.0; 16_000]).expect("probs");
        assert_eq!(probs, again);
    }
}
