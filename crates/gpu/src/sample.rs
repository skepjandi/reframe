use std::borrow::Cow;

use half::f16;
use rayon::prelude::*;
use reframe_frame::{Bright, Fine, HalfSample, Sample};

/// A sample the shader can read: bytes, or half floats.
pub trait CardSample: Sample {
    const HALF: bool;
    fn bytes(samples: &[Self]) -> Cow<'_, [u8]>;
    fn load(from: &[u8], samples: &mut [Self]);
}

impl CardSample for u8 {
    const HALF: bool = false;

    fn bytes(samples: &[u8]) -> Cow<'_, [u8]> {
        Cow::Borrowed(samples)
    }

    fn load(from: &[u8], samples: &mut [u8]) {
        samples.copy_from_slice(from);
    }
}

/// Samples that one thread converts at a time.
const PART: usize = 1 << 16;

macro_rules! half {
    ($sample:ty) => {
        impl CardSample for $sample {
            const HALF: bool = true;

            fn bytes(samples: &[$sample]) -> Cow<'_, [u8]> {
                let mut bytes = vec![0; 2 * samples.len()];
                let parts = bytes.par_chunks_mut(2 * PART);
                parts
                    .zip(samples.par_chunks(PART))
                    .for_each(|(to, samples)| {
                        for (to, sample) in to.as_chunks_mut::<2>().0.iter_mut().zip(samples) {
                            *to = sample.half().to_ne_bytes();
                        }
                    });
                Cow::Owned(bytes)
            }

            fn load(from: &[u8], samples: &mut [$sample]) {
                let parts = samples.par_chunks_mut(PART).zip(from.par_chunks(2 * PART));
                parts.for_each(|(samples, from)| {
                    for (sample, from) in samples.iter_mut().zip(from.as_chunks::<2>().0) {
                        *sample = <$sample>::from_half(f16::from_ne_bytes(*from));
                    }
                });
            }
        }
    };
}

half!(Fine);
half!(Bright);
