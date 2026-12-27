//! Draws the pages of the trial with Blitz (#354): `html-trial <pages> <fonts> <out>`.
//!
//! Writes some frames of each page as PNG, and `result.json` with hashes and times.

use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyrender::ImageRenderer;
use anyrender_tiny_skia::TinySkiaImageRenderer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;
use parley::fontique::{Blob, Collection, CollectionOptions, GenericFamily, Script, SourceCache};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Outcome<T> = Result<T, Box<dyn Error>>;

const RATE: u32 = 30;
/// Frames that are written and compared between platforms and with Chrome.
const SHOWN: [u32; 5] = [0, 15, 45, 90, 120];

/// Gives a page what lies inside of it (`data:`), and nothing else. Remembers what it asked for.
#[derive(Default)]
struct Nothing(Mutex<Vec<String>>);

impl NetProvider for Nothing {
    fn fetch(&self, _: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url.to_string();
        let inside = data_url::DataUrl::process(&url).ok();
        match inside.and_then(|data| data.decode_to_vec().ok()) {
            Some((bytes, _)) => handler.bytes(url, Bytes::from(bytes)),
            None => {
                handler.error(url.clone(), "refused".to_owned());
                self.0.lock().unwrap().push(url);
            }
        }
    }
}

fn fonts(folder: &Path) -> Outcome<FontContext> {
    let mut context = FontContext {
        source_cache: SourceCache::new_shared(),
        collection: Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        }),
    };
    let mut files: Vec<_> = fs::read_dir(folder)?
        .flatten()
        .map(|file| file.path())
        .collect();
    files.sort();
    for file in files
        .iter()
        .filter(|file| file.extension().is_some_and(|end| end == "ttf"))
    {
        let data = Blob::new(Arc::new(fs::read(file)?) as _);
        context.collection.register_fonts(data, None);
    }
    let mut find = |names: &[&str]| -> Vec<_> {
        let ids = names.iter().map(|name| context.collection.family_id(name));
        ids.flatten().collect()
    };
    let behind = find(&[
        "Noto Sans",
        "Noto Sans Arabic",
        "Noto Color Emoji",
        "Noto Sans Symbols 2",
    ]);
    let generics = [
        (GenericFamily::SansSerif, find(&["Inter"])),
        (GenericFamily::SystemUi, find(&["Inter"])),
        (GenericFamily::Serif, find(&["Playfair Display"])),
        (GenericFamily::Monospace, find(&["JetBrains Mono"])),
        (GenericFamily::Cursive, find(&["Caveat"])),
        (GenericFamily::Emoji, find(&["Noto Color Emoji"])),
    ];
    for (generic, first) in generics {
        let ids = first.into_iter().chain(behind.iter().copied());
        context.collection.append_generic_families(generic, ids);
    }
    // For pages that name a font and nothing behind it.
    for script in [b"Latn", b"Arab", b"Zyyy", b"Zinh"].map(|name| Script::from_bytes(*name)) {
        context
            .collection
            .set_fallbacks(script, behind.iter().copied());
    }
    Ok(context)
}

struct Page {
    html: String,
    width: u32,
    height: u32,
}

impl Page {
    /// The first line says `<!-- size: 1920x1080 -->`.
    fn read(file: &Path) -> Outcome<Page> {
        let html = fs::read_to_string(file)?;
        let size = html
            .split("size:")
            .nth(1)
            .and_then(|rest| rest.split("--").next());
        let (width, height) = size
            .and_then(|size| size.trim().split_once('x'))
            .ok_or("no size")?;
        let (width, height) = (width.parse()?, height.parse()?);
        Ok(Page {
            html,
            width,
            height,
        })
    }
}

struct Stage<R: ImageRenderer> {
    document: HtmlDocument,
    renderer: R,
    size: (u32, u32),
    asked: Arc<Nothing>,
    pixels: Vec<u8>,
}

impl<R: ImageRenderer> Stage<R> {
    fn new(page: &Page, fonts: &FontContext, scale: u32) -> Stage<R> {
        let size = (page.width * scale, page.height * scale);
        let asked = Arc::new(Nothing::default());
        let config = DocumentConfig {
            viewport: Some(Viewport::new(
                size.0,
                size.1,
                scale as f32,
                ColorScheme::Light,
            )),
            net_provider: Some(Arc::clone(&asked) as _),
            font_ctx: Some(fonts.clone()),
            ..DocumentConfig::default()
        };
        let mut document = HtmlDocument::from_markup(&page.html, config);
        // Animations begin when they are first seen.
        document.resolve_frame(Timestamp::ZERO);
        Stage {
            document,
            renderer: R::new(size.0, size.1),
            size,
            asked,
            pixels: Vec::new(),
        }
    }

    fn work_out(&mut self, frame: u32) {
        let time = Duration::from_secs(frame.into()) / RATE;
        self.document.resolve_frame(Timestamp::from_duration(time));
    }

    fn draw(&mut self) {
        let (width, height) = self.size;
        let document = &mut self.document;
        self.renderer.reset();
        self.pixels.fill(0);
        let paint = |scene: &mut R::ScenePainter<'_>| {
            blitz_paint::paint_scene(scene, document.as_mut(), 1.0, width, height, 0, 0);
        };
        self.renderer.render_to_vec(paint, &mut self.pixels);
    }

    fn frame(&mut self, frame: u32) -> String {
        self.work_out(frame);
        self.draw();
        let hash = Sha256::digest(&self.pixels);
        hash.iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

fn milliseconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 100_000.0).round() / 100.0
}

/// First frame, and middle and slowest one of those behind it: working out and drawing.
fn speed<R: ImageRenderer>(page: &Page, fonts: &FontContext, scale: u32, count: u32) -> Value {
    let start = Instant::now();
    let mut stage = Stage::<R>::new(page, fonts, scale);
    stage.draw();
    let first = milliseconds(start.elapsed());
    let (mut layout, mut paint, mut both) = (Vec::new(), Vec::new(), Vec::new());
    for frame in 1..=count {
        let start = Instant::now();
        stage.work_out(frame);
        let worked = start.elapsed();
        stage.draw();
        layout.push(milliseconds(worked));
        paint.push(milliseconds(start.elapsed() - worked));
        both.push(milliseconds(start.elapsed()));
    }
    for times in [&mut layout, &mut paint, &mut both] {
        times.sort_by(f64::total_cmp);
    }
    let middle = |times: &[f64]| times[times.len() / 2];
    json!({
        "first": first, "layout": middle(&layout), "paint": middle(&paint),
        "both": middle(&both), "slowest": both[both.len() - 1],
    })
}

fn write_png(file: &Path, (width, height): (u32, u32), premultiplied: &[u8]) -> Outcome<()> {
    let (pixels, _) = premultiplied.as_chunks::<4>();
    let straight = pixels.iter().flat_map(|&[r, g, b, a]| {
        let part = |color: u8| match a {
            0 => 0,
            _ => ((u32::from(color) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8,
        };
        [part(r), part(g), part(b), a]
    });
    let straight: Vec<u8> = straight.collect();
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(fs::File::create(file)?),
        width,
        height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&straight)?;
    Ok(())
}

fn trial<R: ImageRenderer>(
    name: &str,
    stem: &str,
    page: &Page,
    fonts: &FontContext,
    out: &Path,
) -> Outcome<Value> {
    let fresh = || Stage::<R>::new(page, fonts, 1);
    let mut stage = fresh();
    let mut hashes = Vec::new();
    for frame in SHOWN {
        hashes.push(stage.frame(frame));
        write_png(
            &out.join(format!("{stem}-{name}-{frame:03}.png")),
            stage.size,
            &stage.pixels,
        )?;
    }
    let animating = stage.document.is_animating();
    let asked = stage.asked.0.lock().unwrap().clone();

    // The same frame, reached in different ways.
    let alone = fresh().frame(90);
    let mut stage = fresh();
    let mut row = String::new();
    for frame in 0..=90 {
        row = stage.frame(frame);
    }
    stage.frame(200);
    // Blitz does not allow it: a check in debug builds, and nothing in others.
    let back = stage.frame(90);
    Ok(json!({
        "hashes": hashes,
        "alone_as_in_a_row": alone == row,
        "alone_as_with_gaps": alone == hashes[3],
        "back_in_time_is_the_same": alone == back,
        "animating_at_the_end": animating,
        "refused_addresses": asked,
        "ms_1080": speed::<R>(page, fonts, 1, 60),
        "ms_2160": speed::<R>(page, fonts, 2, 10),
    }))
}

/// A page that ends the drawing must not end the trial.
fn guarded(work: impl FnOnce() -> Outcome<Value>) -> Value {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => json!({ "error": error.to_string() }),
        Err(panic) => {
            let text = panic.downcast_ref::<String>().cloned();
            let text = text.or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()));
            json!({ "panic": text })
        }
    }
}

fn main() -> Outcome<()> {
    let folders: Vec<_> = std::env::args().skip(1).collect();
    let [pages, font_folder, out] = folders.as_slice() else {
        return Err("html-trial <pages> <fonts> <out>".into());
    };
    let (out, fonts) = (Path::new(out), fonts(Path::new(font_folder))?);
    fs::create_dir_all(out)?;
    let mut files: Vec<_> = fs::read_dir(pages)?
        .flatten()
        .map(|file| file.path())
        .collect();
    files.retain(|file| file.extension().is_some_and(|end| end == "html"));
    files.sort();
    let mut results = serde_json::Map::new();
    for file in files {
        let stem = file
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        eprintln!("{stem}");
        let page = Page::read(&file)?;
        let vello = || trial::<VelloCpuImageRenderer>("vello", &stem, &page, &fonts, out);
        let tiny = || trial::<TinySkiaImageRenderer>("tiny", &stem, &page, &fonts, out);
        results.insert(
            stem.clone(),
            json!({ "vello": guarded(vello), "tiny": guarded(tiny) }),
        );
    }
    let result = json!({
        "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "pages": results,
    });
    fs::write(
        out.join("result.json"),
        serde_json::to_string_pretty(&result)?,
    )?;
    Ok(())
}
