use std::sync::Arc;

use crate::{Bright, Fine, Frame, FrameError, Raster, Sample};

/// Which kind of picture a project is calculated in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PictureKind {
    /// [`crate::Frame`]
    #[default]
    Normal,
    /// [`crate::DeepFrame`]
    Deep,
    /// [`crate::HdrFrame`]
    Hdr,
}

/// A shared picture of any kind, for caches. Code that calculates takes it out as the kind it works
/// in with [`PictureSample::of`] and gets nothing when it is another.
#[derive(Debug, Clone, PartialEq)]
pub enum Picture {
    Normal(Arc<Raster<u8>>),
    Deep(Arc<Raster<Fine>>),
    Hdr(Arc<Raster<Bright>>),
}

impl Picture {
    pub fn kind(&self) -> PictureKind {
        match self {
            Picture::Normal(_) => PictureKind::Normal,
            Picture::Deep(_) => PictureKind::Deep,
            Picture::Hdr(_) => PictureKind::Hdr,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        match self {
            Picture::Normal(picture) => (picture.width(), picture.height()),
            Picture::Deep(picture) => (picture.width(), picture.height()),
            Picture::Hdr(picture) => (picture.width(), picture.height()),
        }
    }

    /// The picture for a normal screen.
    pub fn to_normal(&self) -> Result<Arc<Frame>, FrameError> {
        match self {
            Picture::Normal(picture) => Ok(Arc::clone(picture)),
            Picture::Deep(picture) => picture.to_normal().map(Arc::new),
            Picture::Hdr(picture) => picture.to_normal().map(Arc::new),
        }
    }

    pub fn bytes(&self) -> usize {
        match self {
            Picture::Normal(picture) => size_of_val(picture.data()),
            Picture::Deep(picture) => size_of_val(picture.data()),
            Picture::Hdr(picture) => size_of_val(picture.data()),
        }
    }
}

/// A sample that has its own kind of picture.
pub trait PictureSample: Sample {
    const KIND: PictureKind;

    fn picture(raster: Arc<Raster<Self>>) -> Picture;
    fn of(picture: &Picture) -> Option<&Arc<Raster<Self>>>;
}

macro_rules! picture_sample {
    ($sample:ty, $kind:ident) => {
        impl PictureSample for $sample {
            const KIND: PictureKind = PictureKind::$kind;

            fn picture(raster: Arc<Raster<$sample>>) -> Picture {
                Picture::$kind(raster)
            }

            fn of(picture: &Picture) -> Option<&Arc<Raster<$sample>>> {
                match picture {
                    Picture::$kind(raster) => Some(raster),
                    _ => None,
                }
            }
        }
    };
}

picture_sample!(u8, Normal);
picture_sample!(Fine, Deep);
picture_sample!(Bright, Hdr);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeepFrame, Frame};

    #[test]
    fn a_picture_comes_out_only_as_what_it_is() {
        let normal = u8::picture(Arc::new(Frame::new(4, 2).unwrap()));
        let deep = Fine::picture(Arc::new(DeepFrame::new(4, 2).unwrap()));
        assert!(u8::of(&normal).is_some() && Fine::of(&normal).is_none());
        assert!(Fine::of(&deep).is_some() && Bright::of(&deep).is_none());
        assert_eq!((normal.kind(), normal.bytes()), (PictureKind::Normal, 32));
        assert_eq!((deep.kind(), deep.bytes()), (PictureKind::Deep, 64));
    }
}
