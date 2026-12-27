//! Makes one picture: `paint <folder with the files> <out.ppm> <width> <height> <seed> <words>
//! [picture.ppm …] [--gap picture.ppm mask.pgm] [--around picture.ppm left top] [--again]`. `--again` makes it twice, to see what
//! keeping the model saves.

use std::error::Error;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use reframe_generate::picture::{Files, Gap, Order, Painter, Picture};

type Outcome<T> = Result<T, Box<dyn Error>>;

/// The size and the bytes of a binary PPM or PGM without comments.
fn read(file: &Path) -> Outcome<(usize, usize, Vec<u8>)> {
    let bytes = std::fs::read(file)?;
    let mut parts = bytes.splitn(4, u8::is_ascii_whitespace);
    let mut next = || parts.next().ok_or("the file is too short");
    let (_, width, height) = (next()?, next()?, next()?);
    let number = |part: &[u8]| Ok::<usize, Box<dyn Error>>(std::str::from_utf8(part)?.parse()?);
    let (width, height) = (number(width)?, number(height)?);
    let rest = next()?;
    let start = rest
        .iter()
        .position(u8::is_ascii_whitespace)
        .ok_or("no pixels")?;
    Ok((width, height, rest[start + 1..].to_vec()))
}

fn picture(file: &str) -> Outcome<Picture> {
    let (width, height, rgb) = read(Path::new(file))?;
    Ok(Picture { width, height, rgb })
}

fn main() -> Outcome<()> {
    let mut words = std::env::args().skip(1);
    let mut next = || words.next().ok_or("an argument is missing");
    let (folder, out) = (PathBuf::from(next()?), PathBuf::from(next()?));
    let mut order = Order {
        width: next()?.parse()?,
        height: next()?.parse()?,
        seed: next()?.parse()?,
        prompt: next()?,
        ..Order::default()
    };
    let mut times = 1;
    while let Ok(word) = next() {
        match word.as_str() {
            "--again" => times = 2,
            "--gap" => {
                order.gap = Some(Gap {
                    picture: picture(&next()?)?,
                    mask: read(Path::new(&next()?))?.2,
                });
            }
            "--around" => {
                let (inside, place) = (picture(&next()?)?, (next()?.parse()?, next()?.parse()?));
                order.gap = Some(Gap::around(&inside, (order.width, order.height), place)?);
            }
            file => order.references.push(picture(file)?),
        }
    }
    let files = Files {
        transformer: folder.join("klein.gguf"),
        encoder: folder.join("qwen3.gguf"),
        decoder: folder.join("vae.safetensors"),
    };
    let painter = Painter::default();
    for _ in 0..times {
        let (start, mut last, mut longest) = (Instant::now(), 0.0, 0.0_f32);
        let mut before = start;
        let picture = painter.paint(&files, &order, &mut |done| {
            longest = longest.max(before.elapsed().as_secs_f32());
            before = Instant::now();
            if done >= last + 0.05 {
                last = done;
                eprintln!(
                    "{:3.0} % {:6.1} s",
                    done * 100.0,
                    start.elapsed().as_secs_f32()
                );
            }
            true
        })?;
        let mut file = std::fs::File::create(&out)?;
        write!(file, "P6\n{} {}\n255\n", picture.width, picture.height)?;
        file.write_all(&picture.rgb)?;
        println!(
            "{:.1} s, longest wait {longest:.1} s",
            start.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
