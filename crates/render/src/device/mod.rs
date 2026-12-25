//! 3D devices: generated models of a phone, tablet, laptop or monitor, drawn in perspective by a
//! deterministic CPU rasterizer with a capture on the screen
//! ([wiki](../../../../docs/wiki/render-crate.md#3d-devices)). Ported from OpenDesigner (MPL-2.0), by the same owner;
//! the golden pictures are the ones made there.
//!
//! A model is a triangle mesh in device space (x right, y up, z toward the viewer), centred on its
//! own box and scaled so that it fits a unit ball. The pose is `Ry(turn) * Rx(tilt) * Rz(roll)`;
//! the camera looks at the origin from the distance that fits the device's own box in the
//! viewport with a margin (so the device fills its box), stepping back for the poses where a
//! turn and a tilt together throw the silhouette wider than the box. The zoom moves that
//! distance. The picture is rasterized by bands of rows into a visibility buffer (supersampled,
//! depth tested), shaded once per visible sample, and averaged down; the soft shadow is added
//! under the device last. Nothing depends on the thread count.

mod flat;
mod math;
mod mesh;
mod models;
mod raster;
mod shade;
mod shadow;
mod texture;

#[cfg(test)]
mod tests;

pub use flat::{Flat, outline};
use reframe_core::graphic::device::Device;
use tiny_skia::Pixmap;

use math::{V3, v3};
use raster::{Camera, NONE, Prepared, Vis};
use shade::{Frag, Shader};
use texture::{Texture, srgb_encode};

/// Everything one device picture needs.
pub struct Scene<'a> {
    pub device: &'a Device,
    /// What the screen shows, premultiplied RGBA with the screen's aspect (from
    /// [`screen_texture_size`]), top row first. `None` is a screen that is off.
    pub screen: Option<&'a Pixmap>,
    pub width: u32,
    pub height: u32,
    /// The part of the picture that is wanted: left, top, width and height. Absent: all of it.
    pub window: Option<[u32; 4]>,
    /// Fewer samples: quicker, with rougher edges.
    pub draft: bool,
}

/// The screen of a device that faces the viewer, in a box: in the units of the box.
pub struct ScreenBox {
    pub middle: [f64; 2],
    pub size: [f64; 2],
    pub radius: f64,
}

pub fn screen_box(device: &Device, width: f64, height: f64) -> ScreenBox {
    if device.flat {
        let outline = flat::outline(device.model);
        let (by, corner) = flat_place(device, &outline, width, height);
        let ([x, y, w, h], radius) = outline.screen;
        let [x, y, w, h, radius] = [x, y, w, h, radius].map(|v| f64::from(v) * by);
        return ScreenBox {
            middle: [corner[0] + x + w / 2.0, corner[1] + y + h / 2.0],
            size: [w, h],
            radius,
        };
    }
    let front = Device {
        turn: 0.0,
        tilt: 0.0,
        roll: 0.0,
        ..device.clone()
    };
    let m = models::model(device.model);
    // Only the shape of the box matters, not its size.
    let finer = 4096.0 / width.max(height).max(1e-6);
    let side = |v: f64| (v * finer).round().max(1.0) as u32;
    let cam = raster::camera(&front, m.half, side(width), side(height));
    let away = cam.d - f64::from(m.screen_centre.z);
    let per_mm = cam.f / away / f64::from(m.mm_per_unit) / finer;
    let of = |unit: f32| f64::from(unit) * cam.f / away / finer;
    ScreenBox {
        middle: [
            width / 2.0 + of(m.screen_centre.x),
            height / 2.0 - of(m.screen_centre.y),
        ],
        size: [m.screen.hw, m.screen.hh].map(|half| f64::from(half) * 2.0 * per_mm),
        radius: f64::from(m.screen.radius) * per_mm,
    }
}

/// Box units per millimetre of a flat device, and where its upper left corner is.
pub fn flat_place(device: &Device, outline: &Flat, width: f64, height: f64) -> (f64, [f64; 2]) {
    let [w, h] = outline.size.map(f64::from);
    let by = (width / w).min(height / h) * raster::MARGIN * device.zoom;
    (by, [(width - w * by) / 2.0, (height - h * by) / 2.0])
}

/// Output rows per band: the unit of parallel work (fixed, so results never depend on threads).
const BAND: usize = 8;
const MAX_SIDE: u32 = 16_384;

/// The size to prepare the screen picture at for a device drawn at `width` x `height`: the
/// screen's own aspect, and at least as many pixels as the screen covers on output at any
/// rotation (perspective included), capped at 4096 a side.
pub fn screen_texture_size(device: &Device, width: u32, height: u32) -> (u32, u32) {
    let aspect = device.model.screen_aspect();
    let (w, h) = (width.max(1), height.max(1));
    let m = models::model(device.model);
    let cam = raster::camera(device, m.half, w, h);
    let len = f64::from(m.screen_long);
    let half = len * 0.5;
    // A segment of the screen's long side turned by `t` about its centre: its perspective image.
    let mut best = 0.0f64;
    for deg in 0..90 {
        let t = f64::from(deg).to_radians();
        let s = half * t.sin();
        let denom = (cam.d * cam.d - s * s).max(0.05 * cam.d * cam.d);
        best = best.max(cam.f * len * cam.d * t.cos() / denom);
    }
    let side = best.ceil().clamp(16.0, 4096.0);
    if aspect < 1.0 {
        (((side * aspect).round() as u32).max(1), side as u32)
    } else {
        (side as u32, ((side / aspect).round() as u32).max(1))
    }
}

/// Where the middle of the screen lands in a `width` x `height` picture of `device`, in pixels
/// (`None` when it is behind the eye).
#[cfg(test)]
pub fn screen_center_px(device: &Device, width: u32, height: u32) -> Option<(f32, f32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let m = models::model(device.model);
    let cam = raster::camera(device, m.half, width, height);
    let rot = raster::pose(device.tilt, device.turn, device.roll);
    raster::project(&cam, &rot, m.screen_centre).map(|(x, y)| (x as f32, y as f32))
}

/// The device on a transparent `width` x `height` pixmap (premultiplied), with its shadow.
/// `None` when the size is empty or too large to allocate.
pub fn render_device(scene: &Scene) -> Option<Pixmap> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(16));
    render_device_with_threads(scene, threads)
}

/// [`render_device`] on exactly `threads` threads; the picture is identical for any count.
pub fn render_device_with_threads(scene: &Scene, threads: usize) -> Option<Pixmap> {
    let [left, top, w, h] = scene.window.unwrap_or([0, 0, scene.width, scene.height]);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let mut pix = Pixmap::new(w, h)?;
    let threads = threads.max(1);
    let d = scene.device;
    let model = models::model(d.model);
    let ss = match scene.draft {
        true => 1,
        false => supersample(scene.width, scene.height),
    };
    let whole = raster::camera(d, model.half, scene.width, scene.height);
    let cam = Camera {
        cx: whole.cx - f64::from(left),
        cy: whole.cy - f64::from(top),
        ..whole
    };
    let rot = raster::pose(d.tilt, d.turn, d.roll);
    let prepared = raster::prepare(&model.mesh, &rot, &cam, ss);

    let (wu, hu) = (w as usize, h as usize);
    let bands = hu.div_ceil(BAND);
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); bands];
    for (i, p) in prepared.prims.iter().enumerate() {
        let (lo, hi) = p.rows(BAND * ss, bands);
        for bin in &mut bins[lo..=hi] {
            bin.push(i as u32);
        }
    }

    let texture = scene
        .screen
        .map(|s| Texture::new(s, mips_needed(s, model, &cam, &rot, ss), threads));
    let shader = Shader::new(
        model,
        d.light,
        [d.finish.r, d.finish.g, d.finish.b],
        d.glare.clamp(0.0, 1.0),
        texture,
    );
    let ctx = Ctx {
        prepared: &prepared,
        shader: &shader,
        bins: &bins,
        cam,
        ss,
        w: wu,
        mm_per_unit: model.mm_per_unit,
        mesh: &model.mesh,
    };

    let workers = threads.min(bands);
    {
        let mut groups: Vec<Vec<(usize, &mut [u8])>> = (0..workers).map(|_| Vec::new()).collect();
        for (i, chunk) in pix.data_mut().chunks_mut(BAND * wu * 4).enumerate() {
            groups[i % workers].push((i, chunk));
        }
        let run = |group: Vec<(usize, &mut [u8])>| {
            let mut vis = Vis::new(BAND * ss * wu * ss);
            for (band, out) in group {
                render_band(&ctx, band, out, &mut vis);
            }
        };
        if workers == 1 {
            for g in groups {
                run(g);
            }
        } else {
            std::thread::scope(|s| {
                for g in groups {
                    let run = &run;
                    s.spawn(move || run(g));
                }
            });
        }
    }
    let strength = d.shadow.clamp(0.0, 1.0) as f32;
    if strength > 0.0 {
        let (full_w, full_h) = (scene.width as usize, scene.height as usize);
        let part = shadow::Part {
            left: left as usize,
            top: top as usize,
            w: wu,
            h: hu,
            full_w,
            full_h,
        };
        // Of a part, the outline of the whole device has to be found first.
        let outline = ((wu, hu) != (full_w, full_h)).then(|| {
            let by = shadow::coarse(full_w, full_h);
            silhouette(
                model,
                &rot,
                &whole,
                by,
                full_w.div_ceil(by),
                full_h.div_ceil(by),
            )
        });
        shadow::apply(pix.data_mut(), part, outline, strength, d.light, threads);
    }
    Some(pix)
}

/// How much of each cell of `by` x `by` pixels the device covers.
fn silhouette(
    model: &models::Model,
    rot: &math::Mat3,
    cam: &Camera,
    by: usize,
    w: usize,
    h: usize,
) -> Vec<f32> {
    const SAMPLES: usize = 2;
    let small = 1.0 / by as f64;
    let cam = Camera {
        f: cam.f * small,
        cx: cam.cx * small,
        cy: cam.cy * small,
        ..*cam
    };
    let prepared = raster::prepare(&model.mesh, rot, &cam, SAMPLES);
    let every: Vec<u32> = (0..prepared.prims.len() as u32).collect();
    let (across, down) = (w * SAMPLES, h * SAMPLES);
    let mut vis = Vis::new(across * down);
    raster::raster_band(&prepared.prims, &every, 0, down, across, &mut vis);
    let mut cells = vec![0.0; w * h];
    for (at, tri) in vis.tri.iter().enumerate() {
        if *tri != NONE {
            let (x, y) = (at % across / SAMPLES, at / across / SAMPLES);
            cells[y * w + x] += 1.0 / (SAMPLES * SAMPLES) as f32;
        }
    }
    cells
}

/// Samples per output pixel along each axis: more for small pictures, which can afford it.
fn supersample(w: u32, h: u32) -> usize {
    let px = u64::from(w) * u64::from(h);
    if px <= 16_384 {
        4
    } else if px <= 100_000 {
        3
    } else {
        2
    }
}

/// How many mip levels the screen picture needs: enough that its smallest projected edge is
/// not drawn with more than one texel per sample.
fn mips_needed(
    tex: &Pixmap,
    m: &models::Model,
    cam: &Camera,
    rot: &math::Mat3,
    ss: usize,
) -> usize {
    let (hw, hh) = (m.screen.hw / m.mm_per_unit, m.screen.hh / m.mm_per_unit);
    let c = m.screen_centre;
    let corner = |sx: f32, sy: f32| raster::project(cam, rot, c + v3(sx * hw, sy * hh, 0.0));
    let (Some(tl), Some(tr), Some(bl), Some(br)) = (
        corner(-1.0, 1.0),
        corner(1.0, 1.0),
        corner(-1.0, -1.0),
        corner(1.0, -1.0),
    ) else {
        return 12;
    };
    let dist = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) * ss as f64;
    let across = dist(tl, tr).min(dist(bl, br)).max(1e-3);
    let down = dist(tl, bl).min(dist(tr, br)).max(1e-3);
    let ratio = (f64::from(tex.width()) / across).max(f64::from(tex.height()) / down);
    if ratio <= 1.0 {
        0
    } else {
        (ratio.log2().ceil() as usize).min(12)
    }
}

struct Ctx<'a> {
    prepared: &'a Prepared,
    shader: &'a Shader<'a>,
    bins: &'a [Vec<u32>],
    cam: Camera,
    ss: usize,
    w: usize,
    mm_per_unit: f32,
    mesh: &'a mesh::Mesh,
}

impl Ctx<'_> {
    fn corners(&self, tri: u32) -> [usize; 3] {
        let i = self.mesh.t[tri as usize].i;
        [i[0] as usize, i[1] as usize, i[2] as usize]
    }

    fn uv_at(&self, tri: u32, wb: [f32; 2]) -> [f32; 2] {
        let [a, b, c] = self.corners(tri);
        let v = &self.prepared.verts;
        let w2 = 1.0 - wb[0] - wb[1];
        [
            wb[0] * v[a].uv[0] + wb[1] * v[b].uv[0] + w2 * v[c].uv[0],
            wb[0] * v[a].uv[1] + wb[1] * v[b].uv[1] + w2 * v[c].uv[1],
        ]
    }

    fn shade_sample(&self, vis: &Vis, i: usize, ws: usize, rows: usize) -> V3 {
        let tri = vis.tri[i];
        let wb = vis.wb[i];
        let [a, b, c] = self.corners(tri);
        let v = &self.prepared.verts;
        let w2 = 1.0 - wb[0] - wb[1];
        let p = v[a].p * wb[0] + v[b].p * wb[1] + v[c].p * w2;
        let n = (v[a].n * wb[0] + v[b].n * wb[1] + v[c].n * w2).norm();
        let uv = self.uv_at(tri, wb);
        let mat = self.mesh.t[tri as usize].mat;
        let mut fp = 0.0f32;
        if matches!(mat, mesh::Mat::Front | mesh::Mat::Deck) {
            let (x, y) = (i % ws, i / ws);
            let nx = if x + 1 < ws { i + 1 } else { i - 1 };
            let ny = if (y + 1) < rows { i + ws } else { i - ws };
            for j in [nx, ny] {
                let t = vis.tri[j];
                if t != NONE
                    && self.mesh.t[t as usize].mat == mat
                    && (vis.depth[j] / vis.depth[i] - 1.0).abs() < 0.05
                {
                    let o = self.uv_at(t, vis.wb[j]);
                    fp = fp.max((o[0] - uv[0]).hypot(o[1] - uv[1]));
                }
            }
            if fp == 0.0 {
                fp = -p.z / (self.cam.f as f32 * self.ss as f32) * self.mm_per_unit;
            }
        }
        self.shader.shade(&Frag { p, n, uv, fp, mat })
    }
}

fn render_band(ctx: &Ctx, band: usize, out: &mut [u8], vis: &mut Vis) {
    let ss = ctx.ss;
    let rows = out.len() / (ctx.w * 4);
    let (rs, ws) = (rows * ss, ctx.w * ss);
    vis.clear(rs * ws);
    raster::raster_band(
        &ctx.prepared.prims,
        &ctx.bins[band],
        band * BAND * ss,
        rs,
        ws,
        vis,
    );
    let inv = 1.0 / (ss * ss) as f32;
    for yo in 0..rows {
        for xo in 0..ctx.w {
            let mut acc = V3::ZERO;
            let mut cov = 0u32;
            for sy in 0..ss {
                for sx in 0..ss {
                    let i = (yo * ss + sy) * ws + xo * ss + sx;
                    if vis.tri[i] != NONE {
                        acc += ctx.shade_sample(vis, i, ws, rs);
                        cov += 1;
                    }
                }
            }
            if cov == 0 {
                continue;
            }
            let alpha = cov as f32 * inv;
            let straight = acc * (1.0 / cov as f32);
            let px = &mut out[(yo * ctx.w + xo) * 4..][..4];
            let enc = |l: f32| (srgb_encode(l) * alpha * 255.0).round() as u8;
            px[0] = enc(straight.x);
            px[1] = enc(straight.y);
            px[2] = enc(straight.z);
            px[3] = (alpha * 255.0).round() as u8;
        }
    }
}
