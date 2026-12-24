use rayon::prelude::*;
use reframe_frame::{MAX_DIMENSION, Raster, Sample};

use crate::error::EngineError;

pub(crate) fn check_dims(width: u32, height: u32) -> Result<(), EngineError> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(reframe_frame::FrameError::BadDimensions(width, height).into());
    }
    Ok(())
}

/// Allocates a frame and fills each row in parallel. `fill(y, row)` receives the row index and
/// that row's RGBA samples.
pub(crate) fn build_frame<S: Sample, F>(
    width: u32,
    height: u32,
    fill: F,
) -> Result<Raster<S>, EngineError>
where
    F: Fn(u32, &mut [S]) + Sync + Send,
{
    check_dims(width, height)?;
    let row_len = width as usize * 4;
    let mut data = vec![S::default(); row_len * height as usize];
    data.par_chunks_mut(row_len)
        .enumerate()
        .for_each(|(y, row)| fill(y as u32, row));
    Ok(Raster::from_rgba(width, height, data)?)
}

pub(crate) fn finite(field: &'static str, value: f32) -> Result<f32, EngineError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(EngineError::NonFinite { field })
    }
}

pub(crate) fn in_range(
    field: &'static str,
    value: f32,
    min: f32,
    max: f32,
) -> Result<f32, EngineError> {
    finite(field, value)?;
    if value < min || value > max {
        return Err(EngineError::OutOfRange {
            field,
            min: f64::from(min),
            max: f64::from(max),
        });
    }
    Ok(value)
}

pub(crate) fn same_size<S: Sample>(
    expected: &Raster<S>,
    got: &Raster<S>,
) -> Result<(), EngineError> {
    if expected.width() != got.width() || expected.height() != got.height() {
        return Err(EngineError::SizeMismatch {
            expected_w: expected.width(),
            expected_h: expected.height(),
            got_w: got.width(),
            got_h: got.height(),
        });
    }
    Ok(())
}

pub(crate) fn px<S: Sample>(frame: &Raster<S>, x: u32, y: u32) -> [S; 4] {
    let i = (y as usize * frame.width() as usize + x as usize) * 4;
    let d = frame.data();
    [d[i], d[i + 1], d[i + 2], d[i + 3]]
}
