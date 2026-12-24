//! Layer composition: the frame-graph precursor. No dependency on the project model.

use reframe_frame::{Light, Raster, Sample};

use crate::background::Background;
use crate::blend::{BlendMode, composite_with};
use crate::error::EngineError;
use crate::mask::Mask;
use crate::transform::{Sampler, Transform};

/// One picture to draw: transformed onto the canvas, then blended with `opacity` and `mask`.
#[derive(Debug, Clone, Copy)]
pub struct Layer<'a, S> {
    pub frame: &'a Raster<S>,
    pub transform: Transform,
    pub opacity: f32,
    pub blend: BlendMode,
    /// Canvas-sized mask applied after the transform.
    pub mask: Option<&'a Mask>,
    /// Stacking order: lower draws first (bottom). Equal orders keep slice order.
    pub order: i32,
}

impl<'a, S: Sample> Layer<'a, S> {
    /// A fully opaque `Normal` layer at order 0.
    pub fn new(frame: &'a Raster<S>, transform: Transform) -> Layer<'a, S> {
        Layer {
            frame,
            transform,
            opacity: 1.0,
            blend: BlendMode::Normal,
            mask: None,
            order: 0,
        }
    }
}

/// Renders `background`, then draws every layer bottom to top. Each layer's transform and blend
/// run in one fused pass; the result equals transforming into a temporary frame and calling
/// [`composite`](crate::composite) (the tests assert this).
pub fn render_layers<S: Sample>(
    canvas_width: u32,
    canvas_height: u32,
    background: &Background<'_, S>,
    layers: &[Layer<'_, S>],
) -> Result<Raster<S>, EngineError> {
    let mut canvas = background.render(canvas_width, canvas_height)?;
    let mut order: Vec<usize> = (0..layers.len()).collect();
    order.sort_by_key(|i| layers[*i].order);
    for i in order {
        let layer = &layers[i];
        let sampler = Sampler::new(layer.frame, &layer.transform, canvas_width, canvas_height)?;
        composite_with(
            Light::Encoded,
            &mut canvas,
            layer.blend,
            layer.opacity,
            layer.mask,
            |x, y| sampler.pixel(x, y),
        )?;
    }
    Ok(canvas)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::composite;
    use crate::generate::noise;
    use crate::mask::{MaskShape, MaskSpec};
    use crate::transform::{Sampling, transform_frame};
    use reframe_frame::Frame;

    const BLACK: Background<'static, u8> = Background::Solid([0, 0, 0, 255]);

    #[test]
    fn no_layers_renders_the_background() {
        let out = render_layers(3, 2, &Background::Solid([5, 6, 7, 255]), &[]).unwrap();
        assert!(out.data().chunks_exact(4).all(|p| p == [5, 6, 7, 255]));
    }

    #[test]
    fn identity_opaque_layer_replaces_the_canvas() {
        let src = Frame::filled(6, 4, [1, 2, 3, 255]).unwrap();
        let out = render_layers(6, 4, &BLACK, &[Layer::new(&src, Transform::default())]).unwrap();
        assert_eq!(out, src);
    }

    #[test]
    fn fused_path_equals_transform_then_composite() {
        let a = noise(20, 15, 1).unwrap();
        let b = noise(9, 9, 2).unwrap();
        let mask = MaskSpec::new(MaskShape::Circle {
            center: [0.5, 0.5],
            radius: 0.4,
        })
        .render(24, 18)
        .unwrap();
        let ta = Transform {
            rotation_deg: 13.0,
            ..Transform::default()
        };
        let tb = Transform {
            scale: [1.5, 0.7],
            position: [3.3, -2.1],
            sampling: Sampling::Bicubic,
            ..Transform::default()
        };
        let layers = [
            Layer {
                opacity: 0.8,
                blend: BlendMode::Overlay,
                mask: Some(&mask),
                order: 1,
                ..Layer::new(&b, tb)
            },
            Layer {
                blend: BlendMode::Multiply,
                ..Layer::new(&a, ta)
            },
        ];
        let bg = Background::Solid([90, 120, 200, 255]);
        let fused = render_layers(24, 18, &bg, &layers).unwrap();

        let mut reference = bg.render(24, 18).unwrap();
        let ra = transform_frame(&a, &ta, 24, 18).unwrap();
        composite(&mut reference, &ra, BlendMode::Multiply, 1.0, None).unwrap();
        let rb = transform_frame(&b, &tb, 24, 18).unwrap();
        composite(&mut reference, &rb, BlendMode::Overlay, 0.8, Some(&mask)).unwrap();
        assert_eq!(fused, reference);
    }

    #[test]
    fn order_decides_stacking_and_ties_keep_slice_order() {
        let red = Frame::filled(2, 2, [255, 0, 0, 255]).unwrap();
        let blue = Frame::filled(2, 2, [0, 0, 255, 255]).unwrap();
        let t = Transform::default();
        let blue_on_top = [
            Layer {
                order: 5,
                ..Layer::new(&blue, t)
            },
            Layer {
                order: 1,
                ..Layer::new(&red, t)
            },
        ];
        let out = render_layers(2, 2, &BLACK, &blue_on_top).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [0, 0, 255, 255]);
        let tie = [Layer::new(&red, t), Layer::new(&blue, t)];
        let out = render_layers(2, 2, &BLACK, &tie).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [0, 0, 255, 255]);
        let negative = [
            Layer::new(&blue, t),
            Layer {
                order: -1,
                ..Layer::new(&red, t)
            },
        ];
        let out = render_layers(2, 2, &BLACK, &negative).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [0, 0, 255, 255]);
    }

    #[test]
    fn opacity_and_blend_apply() {
        let white = Frame::filled(2, 2, [255, 255, 255, 255]).unwrap();
        let layer = Layer {
            opacity: 0.5,
            ..Layer::new(&white, Transform::default())
        };
        let out = render_layers(2, 2, &BLACK, &[layer]).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [128, 128, 128, 255]);
        let grey = Frame::filled(2, 2, [100, 100, 100, 255]).unwrap();
        let layer = Layer {
            blend: BlendMode::Difference,
            ..Layer::new(&grey, Transform::default())
        };
        let bg = Background::Solid([160, 160, 160, 255]);
        let out = render_layers(2, 2, &bg, &[layer]).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [60, 60, 60, 255]);
    }

    #[test]
    fn errors_propagate() {
        let src = Frame::filled(2, 2, [1, 1, 1, 255]).unwrap();
        let bad_t = Transform {
            scale: [f32::NAN, 1.0],
            ..Transform::default()
        };
        assert!(render_layers(2, 2, &BLACK, &[Layer::new(&src, bad_t)]).is_err());
        let bad_opacity = Layer {
            opacity: 2.0,
            ..Layer::new(&src, Transform::default())
        };
        assert!(render_layers(2, 2, &BLACK, &[bad_opacity]).is_err());
        let wrong_mask = Mask::filled(1, 1, 255).unwrap();
        let masked = Layer {
            mask: Some(&wrong_mask),
            ..Layer::new(&src, Transform::default())
        };
        assert!(render_layers(2, 2, &BLACK, &[masked]).is_err());
        assert!(render_layers(0, 2, &BLACK, &[]).is_err());
    }

    #[test]
    fn deterministic_across_thread_counts() {
        let a = noise(64, 48, 1).unwrap();
        let b = noise(32, 32, 2).unwrap();
        let layers = [
            Layer {
                blend: BlendMode::SoftLight,
                opacity: 0.7,
                ..Layer::new(
                    &a,
                    Transform {
                        rotation_deg: 7.0,
                        sampling: Sampling::Bicubic,
                        ..Transform::default()
                    },
                )
            },
            Layer::new(
                &b,
                Transform {
                    scale: [0.6, 0.6],
                    rotation_deg: -30.0,
                    ..Transform::default()
                },
            ),
        ];
        let run = |threads| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| render_layers(80, 60, &BLACK, &layers).unwrap())
        };
        let one = run(1);
        assert_eq!(one, run(2));
        assert_eq!(one, run(7));
    }

    #[test]
    fn one_by_one_canvas() {
        let src = Frame::filled(1, 1, [9, 9, 9, 255]).unwrap();
        let out = render_layers(1, 1, &BLACK, &[Layer::new(&src, Transform::default())]).unwrap();
        assert_eq!(out.pixel(0, 0).unwrap(), [9, 9, 9, 255]);
    }
}
