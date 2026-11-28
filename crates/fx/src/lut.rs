//! Adobe/Resolve `.cube` look-up tables: strict parsing, generation and interpolation.

use crate::color::clamp01;

/// Largest accepted `.cube` file. A 65^3 table is about 10 MB of text.
pub const MAX_CUBE_BYTES: usize = 32 * 1024 * 1024;
pub const MIN_SIZE: usize = 2;
pub const MAX_SIZE_3D: usize = 65;
pub const MAX_SIZE_1D: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LutError {
    #[error("cube file is {0} bytes; the limit is {MAX_CUBE_BYTES}")]
    TooLarge(usize),
    #[error("cube file is not valid UTF-8")]
    NotUtf8,
    #[error("line {line}: unknown or malformed keyword `{text}`")]
    BadKeyword { line: usize, text: String },
    #[error("line {line}: `{text}` is not a finite number")]
    BadNumber { line: usize, text: String },
    #[error("line {line}: a data row needs exactly three numbers")]
    BadDataRow { line: usize },
    #[error("line {line}: table size declared twice")]
    DuplicateSize { line: usize },
    #[error("line {line}: size {size} outside {min}..={max}")]
    SizeOutOfRange {
        line: usize,
        size: usize,
        min: usize,
        max: usize,
    },
    #[error("no LUT_1D_SIZE or LUT_3D_SIZE before the data")]
    MissingSize,
    #[error("domain minimum must be below domain maximum on every channel")]
    BadDomain,
    #[error("table has {got} rows, expected {expected}")]
    WrongRowCount { expected: usize, got: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    Trilinear,
    #[default]
    Tetrahedral,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LutKind {
    OneD,
    ThreeD,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lut {
    pub title: Option<String>,
    pub kind: LutKind,
    pub size: usize,
    pub domain_min: [f32; 3],
    pub domain_max: [f32; 3],
    /// 1D: `size` rows. 3D: `size^3` rows with red varying fastest, then green, then blue.
    pub table: Vec<[f32; 3]>,
}

impl Lut {
    pub fn identity_1d(size: usize) -> Result<Lut, LutError> {
        check_size(0, LutKind::OneD, size)?;
        let table = (0..size)
            .map(|i| {
                let v = i as f32 / (size - 1) as f32;
                [v, v, v]
            })
            .collect();
        Ok(Lut::new(LutKind::OneD, size, table))
    }

    pub fn identity_3d(size: usize) -> Result<Lut, LutError> {
        Lut::from_fn_3d(size, |rgb| rgb)
    }

    /// A 3D table sampled from `f`, which maps inputs in 0..1 to outputs (clamped on use).
    pub fn from_fn_3d(size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> Result<Lut, LutError> {
        check_size(0, LutKind::ThreeD, size)?;
        let step = 1.0 / (size - 1) as f32;
        let mut table = Vec::with_capacity(size * size * size);
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    table.push(f([r as f32 * step, g as f32 * step, b as f32 * step]));
                }
            }
        }
        Ok(Lut::new(LutKind::ThreeD, size, table))
    }

    fn new(kind: LutKind, size: usize, table: Vec<[f32; 3]>) -> Lut {
        Lut {
            title: None,
            kind,
            size,
            domain_min: [0.0; 3],
            domain_max: [1.0; 3],
            table,
        }
    }

    pub fn parse_cube_bytes(bytes: &[u8]) -> Result<Lut, LutError> {
        if bytes.len() > MAX_CUBE_BYTES {
            return Err(LutError::TooLarge(bytes.len()));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| LutError::NotUtf8)?;
        Lut::parse_cube(text)
    }

    pub fn parse_cube(text: &str) -> Result<Lut, LutError> {
        if text.len() > MAX_CUBE_BYTES {
            return Err(LutError::TooLarge(text.len()));
        }
        let mut parser = CubeParser::default();
        for (index, raw) in text.lines().enumerate() {
            parser.line(index + 1, raw)?;
        }
        parser.finish()
    }

    /// Samples the table at `rgb` (0..1 per channel, clamped); result is not clamped.
    pub fn sample(&self, rgb: [f32; 3], mode: Interpolation) -> [f32; 3] {
        let mut p = [0.0; 3];
        for c in 0..3 {
            let span = self.domain_max[c] - self.domain_min[c];
            p[c] = clamp01((rgb[c] - self.domain_min[c]) / span);
        }
        match self.kind {
            LutKind::OneD => self.sample_1d(p),
            LutKind::ThreeD => match mode {
                Interpolation::Trilinear => self.sample_trilinear(p),
                Interpolation::Tetrahedral => self.sample_tetrahedral(p),
            },
        }
    }

    fn sample_1d(&self, p: [f32; 3]) -> [f32; 3] {
        let last = self.size - 1;
        let mut out = [0.0; 3];
        for c in 0..3 {
            let pos = p[c] * last as f32;
            let i0 = (pos.floor() as usize).min(last);
            let i1 = (i0 + 1).min(last);
            let t = pos - i0 as f32;
            out[c] = self.table[i0][c] + (self.table[i1][c] - self.table[i0][c]) * t;
        }
        out
    }

    fn cell(&self, p: [f32; 3]) -> ([usize; 3], [f32; 3]) {
        let last = self.size - 1;
        let mut base = [0usize; 3];
        let mut frac = [0.0f32; 3];
        for c in 0..3 {
            let pos = p[c] * last as f32;
            let i = (pos.floor() as usize).min(last.saturating_sub(1));
            base[c] = i;
            frac[c] = pos - i as f32;
        }
        (base, frac)
    }

    fn at(&self, r: usize, g: usize, b: usize) -> [f32; 3] {
        self.table[r + g * self.size + b * self.size * self.size]
    }

    fn sample_trilinear(&self, p: [f32; 3]) -> [f32; 3] {
        let ([r, g, b], [fr, fg, fb]) = self.cell(p);
        let mut out = [0.0; 3];
        for (c, slot) in out.iter_mut().enumerate() {
            let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let c00 = lerp(self.at(r, g, b)[c], self.at(r + 1, g, b)[c], fr);
            let c10 = lerp(self.at(r, g + 1, b)[c], self.at(r + 1, g + 1, b)[c], fr);
            let c01 = lerp(self.at(r, g, b + 1)[c], self.at(r + 1, g, b + 1)[c], fr);
            let c11 = lerp(
                self.at(r, g + 1, b + 1)[c],
                self.at(r + 1, g + 1, b + 1)[c],
                fr,
            );
            *slot = lerp(lerp(c00, c10, fg), lerp(c01, c11, fg), fb);
        }
        out
    }

    fn sample_tetrahedral(&self, p: [f32; 3]) -> [f32; 3] {
        let ([r, g, b], [fr, fg, fb]) = self.cell(p);
        let c000 = self.at(r, g, b);
        let c111 = self.at(r + 1, g + 1, b + 1);
        let (c1, c2, w1, w2, w3, w4);
        // Pick the tetrahedron by the ordering of the fractional parts.
        if fr >= fg {
            if fg >= fb {
                c1 = self.at(r + 1, g, b);
                c2 = self.at(r + 1, g + 1, b);
                (w1, w2, w3, w4) = (1.0 - fr, fr - fg, fg - fb, fb);
            } else if fr >= fb {
                c1 = self.at(r + 1, g, b);
                c2 = self.at(r + 1, g, b + 1);
                (w1, w2, w3, w4) = (1.0 - fr, fr - fb, fb - fg, fg);
            } else {
                c1 = self.at(r, g, b + 1);
                c2 = self.at(r + 1, g, b + 1);
                (w1, w2, w3, w4) = (1.0 - fb, fb - fr, fr - fg, fg);
            }
        } else if fb >= fg {
            c1 = self.at(r, g, b + 1);
            c2 = self.at(r, g + 1, b + 1);
            (w1, w2, w3, w4) = (1.0 - fb, fb - fg, fg - fr, fr);
        } else if fb >= fr {
            c1 = self.at(r, g + 1, b);
            c2 = self.at(r, g + 1, b + 1);
            (w1, w2, w3, w4) = (1.0 - fg, fg - fb, fb - fr, fr);
        } else {
            c1 = self.at(r, g + 1, b);
            c2 = self.at(r + 1, g + 1, b);
            (w1, w2, w3, w4) = (1.0 - fg, fg - fr, fr - fb, fb);
        }
        let mut out = [0.0; 3];
        for c in 0..3 {
            out[c] = w1 * c000[c] + w2 * c1[c] + w3 * c2[c] + w4 * c111[c];
        }
        out
    }
}

fn check_size(line: usize, kind: LutKind, size: usize) -> Result<(), LutError> {
    let max = match kind {
        LutKind::OneD => MAX_SIZE_1D,
        LutKind::ThreeD => MAX_SIZE_3D,
    };
    if !(MIN_SIZE..=max).contains(&size) {
        return Err(LutError::SizeOutOfRange {
            line,
            size,
            min: MIN_SIZE,
            max,
        });
    }
    Ok(())
}

#[derive(Default)]
struct CubeParser {
    title: Option<String>,
    size: Option<(LutKind, usize)>,
    domain_min: Option<[f32; 3]>,
    domain_max: Option<[f32; 3]>,
    rows: Vec<[f32; 3]>,
}

impl CubeParser {
    fn expected_rows(&self) -> usize {
        match self.size {
            Some((LutKind::OneD, n)) => n,
            Some((LutKind::ThreeD, n)) => n * n * n,
            None => 0,
        }
    }

    fn line(&mut self, line: usize, raw: &str) -> Result<(), LutError> {
        let text = raw.trim();
        if text.is_empty() || text.starts_with('#') {
            return Ok(());
        }
        let first = text.split_whitespace().next().unwrap_or_default();
        let starts_alpha = first
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic());
        // `nan`/`inf` start with a letter but are data tokens; keywords are upper case.
        if starts_alpha
            && first
                .chars()
                .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
        {
            return self.keyword(line, first, text);
        }
        self.data_row(line, text)
    }

    fn keyword(&mut self, line: usize, key: &str, text: &str) -> Result<(), LutError> {
        let rest = text[key.len()..].trim();
        let bad = || LutError::BadKeyword {
            line,
            text: text.chars().take(64).collect(),
        };
        match key {
            "TITLE" => {
                self.title = Some(rest.trim_matches('"').to_owned());
                Ok(())
            }
            "LUT_1D_SIZE" | "LUT_3D_SIZE" => {
                if self.size.is_some() {
                    return Err(LutError::DuplicateSize { line });
                }
                let kind = if key == "LUT_1D_SIZE" {
                    LutKind::OneD
                } else {
                    LutKind::ThreeD
                };
                let size: usize = rest.parse().map_err(|_| bad())?;
                check_size(line, kind, size)?;
                self.size = Some((kind, size));
                Ok(())
            }
            "DOMAIN_MIN" => {
                self.domain_min = Some(numbers::<3>(line, rest)?);
                Ok(())
            }
            "DOMAIN_MAX" => {
                self.domain_max = Some(numbers::<3>(line, rest)?);
                Ok(())
            }
            "LUT_1D_INPUT_RANGE" | "LUT_3D_INPUT_RANGE" => {
                let [lo, hi] = numbers::<2>(line, rest)?;
                self.domain_min = Some([lo; 3]);
                self.domain_max = Some([hi; 3]);
                Ok(())
            }
            _ => Err(bad()),
        }
    }

    fn data_row(&mut self, line: usize, text: &str) -> Result<(), LutError> {
        if self.size.is_none() {
            return Err(LutError::MissingSize);
        }
        let row = numbers::<3>(line, text)?;
        if self.rows.len() >= self.expected_rows() {
            return Err(LutError::WrongRowCount {
                expected: self.expected_rows(),
                got: self.rows.len() + 1,
            });
        }
        self.rows.push(row);
        Ok(())
    }

    fn finish(self) -> Result<Lut, LutError> {
        let (kind, size) = self.size.ok_or(LutError::MissingSize)?;
        let expected = self.expected_rows();
        if self.rows.len() != expected {
            return Err(LutError::WrongRowCount {
                expected,
                got: self.rows.len(),
            });
        }
        let domain_min = self.domain_min.unwrap_or([0.0; 3]);
        let domain_max = self.domain_max.unwrap_or([1.0; 3]);
        if (0..3).any(|c| domain_min[c] >= domain_max[c]) {
            return Err(LutError::BadDomain);
        }
        Ok(Lut {
            title: self.title,
            kind,
            size,
            domain_min,
            domain_max,
            table: self.rows,
        })
    }
}

/// Parses exactly `N` whitespace-separated finite floats.
fn numbers<const N: usize>(line: usize, text: &str) -> Result<[f32; N], LutError> {
    let mut out = [0.0f32; N];
    let mut tokens = text.split_whitespace();
    for slot in &mut out {
        let token = tokens.next().ok_or(LutError::BadDataRow { line })?;
        let v: f32 = token.parse().map_err(|_| LutError::BadNumber {
            line,
            text: token.chars().take(32).collect(),
        })?;
        if !v.is_finite() {
            return Err(LutError::BadNumber {
                line,
                text: token.chars().take(32).collect(),
            });
        }
        *slot = v;
    }
    if tokens.next().is_some() {
        return Err(LutError::BadDataRow { line });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(size: usize) -> String {
        let mut s = format!("TITLE \"t\"\nLUT_3D_SIZE {size}\n");
        let step = 1.0 / (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    s += &format!(
                        "{} {} {}\n",
                        r as f32 * step,
                        g as f32 * step,
                        b as f32 * step
                    );
                }
            }
        }
        s
    }

    #[test]
    fn parses_3d_cube_with_comments_and_title() {
        let text = format!("# made by test\n\n{}", cube(3));
        let lut = Lut::parse_cube(&text).unwrap();
        assert_eq!(lut.kind, LutKind::ThreeD);
        assert_eq!(lut.size, 3);
        assert_eq!(lut.title.as_deref(), Some("t"));
        assert_eq!(lut.table.len(), 27);
        assert_eq!(lut.table[1], [0.5, 0.0, 0.0]);
        assert_eq!(lut.table[3], [0.0, 0.5, 0.0]);
        assert_eq!(lut.table[9], [0.0, 0.0, 0.5]);
        assert_eq!(Lut::parse_cube_bytes(text.as_bytes()).unwrap(), lut);
    }

    #[test]
    fn parses_1d_with_domain_and_resolve_input_range() {
        let text = "LUT_1D_SIZE 2\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 2 2 2\n0 0 0\n1 1 1\n";
        let lut = Lut::parse_cube(text).unwrap();
        assert_eq!(lut.kind, LutKind::OneD);
        assert_eq!(lut.domain_max, [2.0; 3]);
        let mid = lut.sample([1.0, 1.0, 1.0], Interpolation::Tetrahedral);
        assert_eq!(mid, [0.5; 3]);
        let r =
            Lut::parse_cube("LUT_1D_INPUT_RANGE 0.0 4.0\nLUT_1D_SIZE 2\n0 0 0\n1 1 1\n").unwrap();
        assert_eq!(r.domain_max, [4.0; 3]);
        let r3 = Lut::parse_cube(&format!("LUT_3D_INPUT_RANGE 0 1\n{}", cube(2))).unwrap();
        assert_eq!(r3.domain_min, [0.0; 3]);
    }

    #[test]
    fn identity_luts_are_near_identity_both_modes() {
        for size in [2usize, 5, 17, 33, 65] {
            let lut = Lut::identity_3d(size).unwrap();
            for mode in [Interpolation::Trilinear, Interpolation::Tetrahedral] {
                for i in 0..=255u32 {
                    for rgb in [
                        [i, i, i],
                        [i, 255 - i, (i * 7) % 256],
                        [(i * 13) % 256, i, 255 - i],
                    ] {
                        let input = rgb.map(|v| v as f32 / 255.0);
                        let out = lut.sample(input, mode);
                        for c in 0..3 {
                            assert!((out[c] - input[c]).abs() < 1e-4, "size {size} {mode:?}");
                        }
                    }
                }
            }
        }
        let one = Lut::identity_1d(256).unwrap();
        assert!((one.sample([0.3, 0.6, 0.9], Interpolation::Trilinear)[1] - 0.6).abs() < 1e-5);
    }

    #[test]
    fn interpolation_modes_agree_on_lattice_and_on_linear_maps() {
        let lut = Lut::from_fn_3d(5, |[r, g, b]| [1.0 - r, g * 0.5, (r + g + b) / 3.0]).unwrap();
        for i in 0..50 {
            let p = [
                i as f32 / 49.0,
                ((i * 7) % 50) as f32 / 49.0,
                ((i * 3) % 50) as f32 / 49.0,
            ];
            let a = lut.sample(p, Interpolation::Trilinear);
            let b = lut.sample(p, Interpolation::Tetrahedral);
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 1e-5, "{p:?}: {a:?} vs {b:?}");
            }
        }
        assert_eq!(
            lut.sample([1.0, 0.0, 0.0], Interpolation::Tetrahedral),
            [0.0, 0.0, 1.0 / 3.0]
        );
    }

    #[test]
    fn tetrahedral_differs_from_trilinear_on_nonlinear_tables() {
        let lut = Lut::from_fn_3d(2, |[r, g, b]| [r * g, g * b, b * r]).unwrap();
        let p = [0.9, 0.5, 0.2];
        let a = lut.sample(p, Interpolation::Trilinear);
        let b = lut.sample(p, Interpolation::Tetrahedral);
        assert!((0..3).any(|c| (a[c] - b[c]).abs() > 1e-3));
    }

    #[test]
    fn sample_clamps_out_of_range_input() {
        let lut = Lut::identity_3d(4).unwrap();
        assert_eq!(
            lut.sample([-3.0, 9.0, 0.5], Interpolation::Tetrahedral)[..2],
            [0.0, 1.0]
        );
    }

    #[test]
    fn hostile_files_are_rejected_with_typed_errors() {
        let ok = cube(2);
        type Case = (String, fn(&LutError) -> bool);
        let cases: Vec<Case> = vec![
            (String::new(), |e| matches!(e, LutError::MissingSize)),
            ("0 0 0\n".into(), |e| matches!(e, LutError::MissingSize)),
            ("LUT_3D_SIZE 1\n".into(), |e| {
                matches!(e, LutError::SizeOutOfRange { size: 1, .. })
            }),
            ("LUT_3D_SIZE 66\n".into(), |e| {
                matches!(e, LutError::SizeOutOfRange { size: 66, .. })
            }),
            ("LUT_1D_SIZE 99999\n".into(), |e| {
                matches!(e, LutError::SizeOutOfRange { .. })
            }),
            ("LUT_3D_SIZE -3\n".into(), |e| {
                matches!(e, LutError::BadKeyword { .. })
            }),
            ("LUT_3D_SIZE abc\n".into(), |e| {
                matches!(e, LutError::BadKeyword { .. })
            }),
            ("LUT_3D_SIZE 2\nLUT_3D_SIZE 2\n".into(), |e| {
                matches!(e, LutError::DuplicateSize { line: 2 })
            }),
            ("LUT_3D_SIZE 2\n0 0 0\n".into(), |e| {
                matches!(
                    e,
                    LutError::WrongRowCount {
                        expected: 8,
                        got: 1
                    }
                )
            }),
            (format!("{ok}1 1 1\n"), |e| {
                matches!(
                    e,
                    LutError::WrongRowCount {
                        expected: 8,
                        got: 9
                    }
                )
            }),
            ("LUT_3D_SIZE 2\n0 0\n".into(), |e| {
                matches!(e, LutError::BadDataRow { line: 2 })
            }),
            ("LUT_3D_SIZE 2\n0 0 0 0\n".into(), |e| {
                matches!(e, LutError::BadDataRow { .. })
            }),
            ("LUT_3D_SIZE 2\n0 0 x\n".into(), |e| {
                matches!(e, LutError::BadNumber { .. })
            }),
            ("LUT_3D_SIZE 2\nnan 0 0\n".into(), |e| {
                matches!(e, LutError::BadNumber { .. })
            }),
            ("LUT_3D_SIZE 2\n0 inf 0\n".into(), |e| {
                matches!(e, LutError::BadNumber { .. })
            }),
            ("LUT_3D_SIZE 2\n0 -inf 0\n".into(), |e| {
                matches!(e, LutError::BadNumber { .. })
            }),
            ("WIBBLE 3\n".into(), |e| {
                matches!(e, LutError::BadKeyword { .. })
            }),
            ("DOMAIN_MIN 0 0\n".into(), |e| {
                matches!(e, LutError::BadDataRow { .. })
            }),
            ("DOMAIN_MIN 0 0 nan\n".into(), |e| {
                matches!(e, LutError::BadNumber { .. })
            }),
            (format!("DOMAIN_MIN 1 0 0\nDOMAIN_MAX 1 1 1\n{ok}"), |e| {
                matches!(e, LutError::BadDomain)
            }),
            (format!("DOMAIN_MIN 0 0 0\nDOMAIN_MAX 0 1 1\n{ok}"), |e| {
                matches!(e, LutError::BadDomain)
            }),
        ];
        for (text, check) in cases {
            let err = Lut::parse_cube(&text).unwrap_err();
            assert!(check(&err), "{text:?} -> {err:?}");
            assert!(!err.to_string().is_empty());
        }
    }

    #[test]
    fn truncated_and_binary_inputs_fail_cleanly() {
        let full = cube(3);
        for cut in [0, 5, 20, full.len() / 2, full.len() - 3] {
            assert!(Lut::parse_cube(&full[..cut]).is_err(), "cut {cut}");
        }
        assert_eq!(
            Lut::parse_cube_bytes(&[0xff, 0xfe, 0x00]),
            Err(LutError::NotUtf8)
        );
        let huge = vec![b'#'; MAX_CUBE_BYTES + 1];
        assert!(matches!(
            Lut::parse_cube_bytes(&huge),
            Err(LutError::TooLarge(_))
        ));
        let huge_text = "#".repeat(MAX_CUBE_BYTES + 1);
        assert!(matches!(
            Lut::parse_cube(&huge_text),
            Err(LutError::TooLarge(_))
        ));
    }

    #[test]
    fn generator_size_errors() {
        assert!(matches!(
            Lut::identity_3d(1),
            Err(LutError::SizeOutOfRange { .. })
        ));
        assert!(Lut::identity_3d(66).is_err());
        assert!(Lut::identity_1d(1).is_err());
        assert!(Lut::identity_1d(20_000).is_err());
    }

    #[test]
    fn crlf_and_trailing_whitespace_are_tolerated() {
        let text = cube(2).replace('\n', "  \r\n");
        assert!(Lut::parse_cube(&text).is_ok());
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_text_never_panics(s in ".{0,300}") {
            let _ = Lut::parse_cube(&s);
        }

        #[test]
        fn keyword_soup_never_panics(
            lines in proptest::collection::vec(
                proptest::sample::select(vec![
                    "LUT_3D_SIZE 2", "LUT_1D_SIZE 2", "0 0 0", "1 1 1", "DOMAIN_MIN 0 0 0",
                    "TITLE x", "# c", "1e99 0 0", "0x10 1 1", "", "LUT_3D_SIZE 0",
                ]),
                0..24,
            )
        ) {
            let _ = Lut::parse_cube(&lines.join("\n"));
        }

        #[test]
        fn sampled_output_stays_in_table_hull(r in -1.0f32..2.0, g in -1.0f32..2.0, b in -1.0f32..2.0) {
            let lut = Lut::identity_3d(9).unwrap();
            for mode in [Interpolation::Trilinear, Interpolation::Tetrahedral] {
                for v in lut.sample([r, g, b], mode) {
                    proptest::prop_assert!((-1e-5..=1.0 + 1e-5).contains(&v));
                }
            }
        }
    }
}
