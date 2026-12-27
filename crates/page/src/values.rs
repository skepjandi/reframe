//! Values of styles as the engine writes them, such as `rgba(1, 2, 3, 0.5)`: read back into numbers.

use cssparser::{ParseError, Parser, Token};

/// Red, green, blue and alpha, each from 0 to 1.
pub type Color = [f64; 4];

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Word(String),
    Number(f64),
    Pixels(f64),
    /// 1 is all of it.
    Share(f64),
    Degrees(f64),
    Seconds(f64),
    Comma,
    /// `/` in colours and corners.
    Slash,
    Function(String, Vec<Value>),
}

pub fn read(css: &str) -> Vec<Value> {
    values(&mut Parser::new(css), 0)
}

fn values(parser: &mut Parser<'_>, depth: usize) -> Vec<Value> {
    let mut found = Vec::new();
    while let Ok(token) = parser.next() {
        let mut opens = None;
        let value = match token {
            // Names of fonts keep their capitals; everything else is written small anyway.
            Token::Ident(word) => Value::Word(word.to_string()),
            Token::QuotedString(text) => Value::Word(text.to_string()),
            Token::UnquotedUrl(url) => {
                Value::Function("url".to_owned(), vec![Value::Word(url.to_string())])
            }
            Token::Number { value, .. } => Value::Number(f64::from(*value)),
            Token::Percentage { unit_value, .. } => Value::Share(f64::from(*unit_value)),
            Token::Dimension { value, unit, .. } => {
                let value = f64::from(*value);
                match unit.to_ascii_lowercase().as_str() {
                    "px" => Value::Pixels(value),
                    "s" => Value::Seconds(value),
                    "ms" => Value::Seconds(value / 1000.0),
                    "deg" => Value::Degrees(value),
                    "rad" => Value::Degrees(value.to_degrees()),
                    "turn" => Value::Degrees(value * 360.0),
                    "grad" => Value::Degrees(value * 0.9),
                    _ => continue,
                }
            }
            Token::Comma => Value::Comma,
            Token::Delim('/') => Value::Slash,
            Token::Function(name) => {
                opens = Some(name.to_ascii_lowercase());
                Value::Comma
            }
            _ => continue,
        };
        match opens {
            None => found.push(value),
            Some(name) if depth < 8 => {
                let mut inside = Vec::new();
                let read = parser.parse_nested_block(|inner| {
                    inside = values(inner, depth + 1);
                    Ok::<_, ParseError<()>>(())
                });
                if read.is_ok() {
                    found.push(Value::Function(name, inside));
                }
            }
            Some(_) => return found,
        }
    }
    found
}

/// Between the commas.
pub fn list(values: &[Value]) -> impl Iterator<Item = &[Value]> {
    let parts = values.split(|value| *value == Value::Comma);
    parts.filter(|part| !part.is_empty())
}

pub fn color(value: &Value) -> Option<Color> {
    match value {
        Value::Word(word) if word == "transparent" => Some([0.0; 4]),
        Value::Function(name, inside) => {
            let space = match inside.first() {
                Some(Value::Word(space)) if name == "color" => space.as_str(),
                _ => name.as_str(),
            };
            let numbers = inside.iter().filter_map(|value| match value {
                Value::Number(number) | Value::Share(number) | Value::Degrees(number) => {
                    Some(*number)
                }
                Value::Word(word) if word == "none" => Some(0.0),
                _ => None,
            });
            let numbers: Vec<f64> = numbers.collect();
            let [a, b, c, rest @ ..] = numbers.as_slice() else {
                return None;
            };
            let [r, g, b] = match space {
                "rgb" | "rgba" => [a / 255.0, b / 255.0, c / 255.0],
                "srgb" => [*a, *b, *c],
                "srgb-linear" => [*a, *b, *c].map(encoded),
                "oklab" => from_oklab([*a, *b, *c]),
                "oklch" => {
                    let (sin, cos) = c.to_radians().sin_cos();
                    from_oklab([*a, b * cos, b * sin])
                }
                _ => return None,
            };
            let alpha = rest.first().copied().unwrap_or(1.0);
            Some([r, g, b, alpha].map(|part| part.clamp(0.0, 1.0)))
        }
        _ => None,
    }
}

fn encoded(linear: f64) -> f64 {
    match linear <= 0.003_130_8 {
        true => linear * 12.92,
        false => 1.055 * linear.powf(1.0 / 2.4) - 0.055,
    }
}

/// By Björn Ottosson, <https://bottosson.github.io/posts/oklab/>.
fn from_oklab([l, a, b]: [f64; 3]) -> [f64; 3] {
    let long = (l + 0.396_337_777_4 * a + 0.215_803_757_3 * b).powi(3);
    let medium = (l - 0.105_561_345_8 * a - 0.063_854_172_8 * b).powi(3);
    let short = (l - 0.089_484_177_5 * a - 1.291_485_548 * b).powi(3);
    [
        4.076_741_662_1 * long - 3.307_711_591_3 * medium + 0.230_969_929_2 * short,
        -1.268_438_004_6 * long + 2.609_757_401_1 * medium - 0.341_319_396_5 * short,
        -0.004_196_086_3 * long - 0.703_418_614_7 * medium + 1.707_614_701 * short,
    ]
    .map(encoded)
}

/// Places in a gradient are fractions of the box.
#[derive(Debug, Clone, PartialEq)]
pub enum Gradient {
    Linear {
        from: [f64; 2],
        to: [f64; 2],
        stops: Vec<(f64, Color)>,
    },
    /// `radius` in pixels, across and down.
    Radial {
        center: [f64; 2],
        radius: [f64; 2],
        stops: Vec<(f64, Color)>,
    },
    /// Clockwise from `angle`, in degrees from the right.
    Conic {
        center: [f64; 2],
        angle: f64,
        stops: Vec<(f64, Color)>,
    },
}

/// A gradient in a box of this size.
pub fn gradient(value: &Value, [w, h]: [f64; 2]) -> Option<Gradient> {
    let Value::Function(name, inside) = value else {
        return None;
    };
    let parts: Vec<&[Value]> = list(inside).collect();
    let is_stop = |part: &[Value]| part.iter().any(|value| color(value).is_some());
    let (head, rest) = match parts.first() {
        Some(first) if !is_stop(first) => (*first, &parts[1..]),
        _ => (&[][..], &parts[..]),
    };
    let (w, h) = (w.max(1.0), h.max(1.0));
    let spot = || match head
        .iter()
        .position(|value| *value == Value::Word("at".into()))
    {
        Some(at) => place(&head[at + 1..], [w, h]),
        None => [0.5, 0.5],
    };
    match name.as_str() {
        "linear-gradient" => {
            let [x, y] = direction(head, [w, h]);
            // The line is as long as it needs to be for the corners to have the first and last colour.
            let half = f64::midpoint((w * x).abs(), (h * y).abs());
            let (dx, dy) = (x * half / w, y * half / h);
            Some(Gradient::Linear {
                from: [0.5 - dx, 0.5 - dy],
                to: [0.5 + dx, 0.5 + dy],
                stops: stops(rest, 2.0 * half)?,
            })
        }
        "radial-gradient" => {
            let center = spot();
            let radius = radius(head, center, [w, h]);
            Some(Gradient::Radial {
                center,
                radius,
                stops: stops(rest, radius[0])?,
            })
        }
        "conic-gradient" => {
            let from = head.iter().find_map(|value| match value {
                Value::Degrees(angle) => Some(*angle),
                _ => None,
            });
            Some(Gradient::Conic {
                center: spot(),
                // CSS counts from the top.
                angle: from.unwrap_or_default() - 90.0,
                stops: stops(rest, 360.0)?,
            })
        }
        _ => None,
    }
}

fn direction(head: &[Value], [w, h]: [f64; 2]) -> [f64; 2] {
    let has = |word: &str| head.contains(&Value::Word(word.to_owned()));
    let angle = head.iter().find_map(|value| match value {
        Value::Degrees(angle) => Some(angle.to_radians()),
        _ => None,
    });
    if let Some(angle) = angle {
        return [angle.sin(), -angle.cos()];
    }
    let x = f64::from(i8::from(has("right")) - i8::from(has("left")));
    let y = f64::from(i8::from(has("bottom")) - i8::from(has("top")));
    match (x == 0.0, y == 0.0) {
        (true, true) => [0.0, 1.0],
        // To a corner: the other two corners have the colour in the middle.
        (false, false) => {
            let long = w.hypot(h);
            [x * h / long, y * w / long]
        }
        _ => [x, y],
    }
}

fn place(values: &[Value], size: [f64; 2]) -> [f64; 2] {
    let mut place = [0.5, 0.5];
    let mut axis = 0;
    for value in values {
        let at = match value {
            Value::Share(share) => *share,
            Value::Pixels(pixels) => pixels / size[axis.min(1)],
            Value::Word(word) => {
                let (on, at) = match word.as_str() {
                    "left" => (0, 0.0),
                    "right" => (0, 1.0),
                    "top" => (1, 0.0),
                    "bottom" => (1, 1.0),
                    _ => (axis.min(1), 0.5),
                };
                place[on] = at;
                axis += 1;
                continue;
            }
            _ => continue,
        };
        if axis < 2 {
            place[axis] = at;
        }
        axis += 1;
    }
    place
}

fn radius(head: &[Value], center: [f64; 2], [w, h]: [f64; 2]) -> [f64; 2] {
    let end = head
        .iter()
        .position(|value| *value == Value::Word("at".into()));
    let head = &head[..end.unwrap_or(head.len())];
    let sizes: Vec<f64> = head
        .iter()
        .filter_map(|value| match value {
            Value::Pixels(pixels) => Some(*pixels),
            _ => None,
        })
        .collect();
    let shares: Vec<f64> = head
        .iter()
        .filter_map(|value| match value {
            Value::Share(share) => Some(*share),
            _ => None,
        })
        .collect();
    match (sizes.as_slice(), shares.as_slice()) {
        ([one], []) => return [*one, *one],
        ([x, y], []) => return [*x, *y],
        ([], [x, y]) => return [x * w, y * h],
        ([y], [x]) => return [x * w, *y],
        _ => {}
    }
    let has = |word: &str| head.contains(&Value::Word(word.to_owned()));
    let (x, y) = (center[0] * w, center[1] * h);
    let is_closest = has("closest-side") || has("closest-corner");
    let side = |a: f64, b: f64| match is_closest {
        true => a.min(b),
        false => a.max(b),
    };
    let (rx, ry) = (side(x, w - x).abs(), side(y, h - y).abs());
    let to_side = has("closest-side") || has("farthest-side");
    match (has("circle"), to_side) {
        (true, true) => [side(rx, ry); 2],
        (true, false) => [rx.hypot(ry); 2],
        (false, true) => [rx, ry],
        // Through the corner, in the proportions of the sides.
        (false, false) => [rx, ry].map(|side| side * std::f64::consts::SQRT_2),
    }
}

/// Colours with their places, from 0 to 1 along a way of this length. Places that are not given are
/// worked out.
fn stops(parts: &[&[Value]], length: f64) -> Option<Vec<(f64, Color)>> {
    let mut found: Vec<(Option<f64>, Color)> = Vec::new();
    for part in parts {
        // A hint for the middle between two colours is left out.
        let Some(own) = part.iter().find_map(color) else {
            continue;
        };
        let places: Vec<f64> = part
            .iter()
            .filter_map(|value| match value {
                Value::Share(share) => Some(*share),
                Value::Pixels(place) | Value::Degrees(place) => Some(place / length.max(1e-6)),
                _ => None,
            })
            .collect();
        match places.as_slice() {
            [] => found.push((None, own)),
            places => found.extend(places.iter().map(|place| (Some(*place), own))),
        }
    }
    let last = found.len().checked_sub(1)?;
    found[0].0.get_or_insert(0.0);
    found[last].0.get_or_insert(1.0);
    let mut done: Vec<(f64, Color)> = Vec::new();
    for (index, (place, own)) in found.iter().enumerate() {
        let before = done.last().map_or(0.0, |(place, _)| *place);
        let place = place.unwrap_or_else(|| {
            let known = found[index..].iter().position(|(place, _)| place.is_some());
            let steps = known.unwrap_or(1);
            let next = found[index + steps].0.unwrap_or(1.0);
            before + (next - before) / (steps + 1) as f64
        });
        done.push((place.max(before), *own));
    }
    Some(done)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shadow {
    pub offset: [f64; 2],
    pub blur: f64,
    pub spread: f64,
    pub color: Color,
    pub inside: bool,
}

/// `box-shadow` and `text-shadow`, the first one on top.
pub fn shadows(css: &str) -> Vec<Shadow> {
    let values = read(css);
    let one = |part: &[Value]| {
        let color = part.iter().find_map(color)?;
        let lengths = part.iter().filter_map(|value| match value {
            Value::Pixels(pixels) | Value::Number(pixels) => Some(*pixels),
            _ => None,
        });
        let lengths: Vec<f64> = lengths.collect();
        let at = |index: usize| lengths.get(index).copied().unwrap_or_default();
        let is_seen = color[3] > 0.0 && lengths.len() >= 2;
        is_seen.then(|| Shadow {
            offset: [at(0), at(1)],
            blur: at(2),
            spread: at(3),
            color,
            inside: part.contains(&Value::Word("inset".to_owned())),
        })
    };
    list(&values).filter_map(one).collect()
}

/// The first length, `0` for a word.
pub fn pixels(css: &str) -> f64 {
    let found = read(css).into_iter().find_map(|value| match value {
        Value::Pixels(pixels) | Value::Number(pixels) => Some(pixels),
        _ => None,
    });
    found.unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    fn one(css: &str) -> Value {
        read(css).remove(0)
    }

    #[test]
    fn colours_are_read_in_every_form() {
        for css in [
            "rgb(255, 0, 0)",
            "color(srgb 1 0 0)",
            "oklch(0.628 0.2577 29.23)",
            "oklab(0.628 0.2249 0.1258)",
        ] {
            let [r, g, b, a] = color(&one(css)).unwrap();
            assert!(r > 0.98 && g < 0.03 && b < 0.03 && close(a, 1.0), "{css}");
        }
        assert!(close(color(&one("rgba(0, 0, 0, 0.5)")).unwrap()[3], 0.5));
        assert!(close(
            color(&one("color(srgb 1 1 1 / 0.25)")).unwrap()[3],
            0.25
        ));
        assert_eq!(color(&one("solid")), None);
    }

    #[test]
    fn gradients_reach_the_corners() {
        let css = "linear-gradient(rgb(0, 0, 0), rgb(1, 1, 1), rgb(2, 2, 2) 40%, rgb(3, 3, 3))";
        let Some(Gradient::Linear { from, to, stops }) = gradient(&one(css), [200.0, 100.0]) else {
            panic!("a line");
        };
        assert_eq!((from, to), ([0.5, 0.0], [0.5, 1.0]));
        let places: Vec<f64> = stops.iter().map(|(place, _)| *place).collect();
        assert!(close(places[1], 0.2) && close(places[2], 0.4) && close(places[3], 1.0));

        let css = "linear-gradient(to right bottom, rgb(0, 0, 0), rgb(1, 1, 1))";
        let Some(Gradient::Linear { from, to, .. }) = gradient(&one(css), [200.0, 100.0]) else {
            panic!("a line");
        };
        // The other two corners are at the middle: at a right angle to the line, in pixels.
        let line = [(to[0] - from[0]) * 200.0, (to[1] - from[1]) * 100.0];
        assert!(close(line[0] * 200.0 - line[1] * 100.0, 0.0));

        let css = "radial-gradient(circle at 25% 50%, rgb(0, 0, 0) 0px, rgb(1, 1, 1) 50px)";
        let Some(Gradient::Radial {
            center,
            radius,
            stops,
        }) = gradient(&one(css), [200.0, 100.0])
        else {
            panic!("a circle");
        };
        assert_eq!(center, [0.25, 0.5]);
        assert!(close(radius[0], 150.0f64.hypot(50.0)) && close(radius[0], radius[1]));
        assert!(close(stops[1].0, 50.0 / radius[0]));
    }

    #[test]
    fn shadows_have_all_their_parts() {
        let found =
            shadows("rgba(0, 0, 0, 0.5) 1px 2px 3px 4px, rgb(1, 1, 1) 0px 5px 0px 0px inset");
        assert_eq!(found.len(), 2);
        assert_eq!(
            (found[0].offset, found[0].blur, found[0].spread),
            ([1.0, 2.0], 3.0, 4.0)
        );
        assert!(found[1].inside && !found[0].inside);
        assert!(shadows("none").is_empty());
    }
}
