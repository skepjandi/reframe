//! Makes one picture: `paint <folder with the files> <out.ppm> <width> <height> <seed> <words>`.

use std::error::Error;
use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use reframe_generate::picture::{Files, Order, paint};

fn main() -> Result<(), Box<dyn Error>> {
    let mut words = std::env::args().skip(1);
    let mut next = || words.next().ok_or("an argument is missing");
    let (folder, out) = (PathBuf::from(next()?), PathBuf::from(next()?));
    let order = Order {
        width: next()?.parse()?,
        height: next()?.parse()?,
        seed: next()?.parse()?,
        prompt: next()?,
    };
    let files = Files {
        transformer: folder.join("klein.gguf"),
        encoder: folder.join("qwen3.gguf"),
        decoder: folder.join("vae.safetensors"),
    };
    let (start, mut last) = (Instant::now(), 0.0);
    let picture = paint(&files, &order, &mut |done| {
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
    let mut file = std::fs::File::create(out)?;
    write!(file, "P6\n{} {}\n255\n", picture.width, picture.height)?;
    file.write_all(&picture.rgb)?;
    println!("{:.1} s", start.elapsed().as_secs_f32());
    Ok(())
}
