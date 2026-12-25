//! Data for a chart from a CSV file or from cells copied out of a spreadsheet.

use super::{MAX_LABELS, MAX_SERIES, Series};

pub const MAX_TABLE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TableError {
    #[error("a table for a chart has at most {MAX_TABLE_BYTES} bytes")]
    TooLarge,
    #[error("a chart has at most {MAX_LABELS} rows and {MAX_SERIES} columns of numbers")]
    TooMany,
    #[error("there are no numbers in it")]
    NoNumbers,
    #[error("row {row}, column {column} is not a number: {text:?}")]
    NotANumber {
        row: usize,
        column: usize,
        text: String,
    },
    #[error("a quote is not closed")]
    Quote,
}

/// Splits it into cells: rows, of which some may be empty, of at most so many `[rows, columns]`.
/// The first line says what stands between them.
pub fn cells(text: &str, most: [usize; 2]) -> Result<Vec<Vec<String>>, TableError> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or("");
    let between = ['\t', ';', ','];
    let between = between.into_iter().find(|c| first.contains(*c));
    let between = between.unwrap_or(',');
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(c) = letters.next() {
        match c {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            _ if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                if rows.len() > most[0] {
                    return Err(TableError::TooMany);
                }
            }
            c if c == between => {
                row.push(std::mem::take(&mut cell));
                if row.len() > most[1] {
                    return Err(TableError::TooMany);
                }
            }
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err(TableError::Quote);
    }
    row.push(cell);
    rows.push(row);
    for cell in rows.iter_mut().flatten() {
        *cell = cell.trim().to_owned();
    }
    Ok(rows)
}

/// A number as people write it: 1,234.5, 1.234,5, $4.20, 12 %, (300) or \u{2212}5.
/// A number as people write it.
pub fn number(text: &str) -> Option<f64> {
    let text = text.trim();
    let (text, below) = match text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inside) => (inside, true),
        None => (text, false),
    };
    let around = |c: char| c.is_whitespace() || matches!(c, '$' | '€' | '£' | '¥' | '%');
    let text = text.trim_matches(around);
    let (text, negative) = match text.strip_prefix(['-', '\u{2212}']) {
        Some(rest) => (rest.trim_start_matches(around), true),
        None => (text.strip_prefix('+').unwrap_or(text), false),
    };
    let plain: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\'')
        .collect();
    let last = plain.rfind([',', '.']);
    let one_kind = plain.matches([',', '.']).count() == 1;
    let is_point = last.is_some_and(|at| {
        let after = plain.len() - at - 1;
        let mark = &plain[at..=at];
        let once = plain.matches(mark).count() == 1;
        // A single comma before three digits stands between thousands.
        once && (!one_kind || mark == "." || after != 3)
    });
    let digits: String = plain
        .char_indices()
        .filter_map(|(at, c)| match c {
            ',' | '.' if is_point && Some(at) == last => Some('.'),
            ',' | '.' => None,
            c => Some(c),
        })
        .collect();
    let simple = |c: char| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+');
    if !digits.starts_with(|c: char| c.is_ascii_digit() || c == '.') || !digits.chars().all(simple)
    {
        return None;
    }
    let value: f64 = digits.parse().ok()?;
    let value = if negative != below { -value } else { value };
    value.is_finite().then_some(value)
}

/// Labels from the first column and a series from every other one, which its first row names. Either
/// may be left out when the table has only numbers. Empty cells are missing values.
pub fn parse(text: &str) -> Result<(Vec<String>, Vec<Series>), TableError> {
    if text.len() > MAX_TABLE_BYTES {
        return Err(TableError::TooLarge);
    }
    let mut rows = cells(text, [MAX_LABELS * 2, MAX_SERIES * 2])?;
    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    let is_number = |cell: &String| number(cell).is_some();
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    let header = rows.first().is_some_and(|row| {
        !row.iter().skip(1).any(is_number) && (width > 1 || !is_number(&row[0]))
    });
    let body = &rows[usize::from(header)..];
    let labelled = width > 1
        && (body
            .iter()
            .any(|row| !row[0].is_empty() && !is_number(&row[0]))
            || header && rows[0][0].is_empty()
            || header && width > 1);
    let from = usize::from(labelled);
    if body.is_empty() || !body.iter().any(|row| row.iter().skip(from).any(is_number)) {
        return Err(TableError::NoNumbers);
    }
    if body.len() > MAX_LABELS || width - from > MAX_SERIES {
        return Err(TableError::TooMany);
    }
    let labels = body.iter().enumerate();
    let labels = labels.map(|(i, row)| match labelled {
        true => row[0].clone(),
        false => (i + 1).to_string(),
    });
    let mut series = Vec::new();
    for column in from..width {
        let name = rows.first().filter(|_| header);
        let name = name.and_then(|row| row.get(column)).cloned();
        let values = body.iter().enumerate().map(|(i, row)| {
            let cell = row.get(column).filter(|cell| !cell.is_empty());
            let Some(cell) = cell else { return Ok(None) };
            let missing = ["-", "–", "—", "n/a", "na", "null"];
            if missing.contains(&cell.to_lowercase().as_str()) {
                return Ok(None);
            }
            number(cell)
                .map(Some)
                .ok_or_else(|| TableError::NotANumber {
                    row: i + 1 + usize::from(header),
                    column: column + 1,
                    text: cell.chars().take(40).collect(),
                })
        });
        series.push(Series {
            values: values.collect::<Result<_, _>>()?,
            ..Series::new(name.unwrap_or_default())
        });
    }
    Ok((labels.collect(), series))
}

/// The other way round: the labels and values as CSV, which [`parse`] reads back.
pub fn write(labels: &[String], series: &[Series]) -> String {
    let cell = |text: &str| match text.contains([',', '"', '\n', '\t', ';']) {
        true => format!("\"{}\"", text.replace('"', "\"\"")),
        false => text.to_owned(),
    };
    let mut out = String::new();
    // A name in the corner tells the first column from numbers.
    out.push_str("Label");
    for one in series {
        out.push(',');
        out.push_str(&cell(&one.name));
    }
    for i in 0..labels.len().max(1) {
        out.push('\n');
        out.push_str(&cell(labels.get(i).map_or("", String::as_str)));
        for one in series {
            out.push(',');
            if let Some(value) = one.values.get(i).copied().flatten() {
                out.push_str(&value.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn numbers_are_read_as_people_write_them() {
        for (text, value) in [
            ("1,234.5", Some(1234.5)),
            ("1.234,5", Some(1234.5)),
            ("1,234", Some(1234.0)),
            ("1.234", Some(1.234)),
            ("1.234.567", Some(1_234_567.0)),
            ("3,5", Some(3.5)),
            ("$4.20", Some(4.2)),
            ("-$4", Some(-4.0)),
            ("12 %", Some(12.0)),
            ("(300)", Some(-300.0)),
            ("\u{2212}5", Some(-5.0)),
            ("1 000 000", Some(1e6)),
            ("1e3", Some(1000.0)),
            ("", None),
            ("Q1", None),
            ("12 apples", None),
            ("inf", None),
            ("1e999", None),
            ("=1+1", None),
        ] {
            assert_eq!(number(text), value, "{text}");
        }
    }

    #[test]
    fn a_table_becomes_labels_and_series() {
        let csv = "Month,Sales,Cost\r\nJan,\"1,200\",800\r\n\"Feb, early\",,900\r\n";
        let (labels, series) = parse(csv).unwrap();
        assert_eq!(labels, ["Jan", "Feb, early"]);
        assert_eq!(series[0].name, "Sales");
        assert_eq!(series[0].values, [Some(1200.0), None]);
        assert_eq!(series[1].values, [Some(800.0), Some(900.0)]);
        // Years are labels when the columns have names, and cells from a spreadsheet have tabs.
        let (labels, series) = parse("Year\tUsers\n2024\t10\n2025\t20").unwrap();
        assert_eq!((labels[1].as_str(), series.len()), ("2025", 1));
        let (labels, series) = parse("3\n5\n8").unwrap();
        assert_eq!((labels.len(), series[0].values[2]), (3, Some(8.0)));
    }

    #[test]
    fn a_table_that_is_written_is_read_back() {
        for csv in [
            "M,A,B\nJan,1,\n\"a, \"\"b\"\"\",-2.5,1e15",
            "3\n5",
            "Y,U\n2024,10",
        ] {
            let (labels, series) = parse(csv).unwrap();
            let again = parse(&write(&labels, &series)).unwrap();
            assert_eq!(again, (labels, series));
        }
    }

    #[test]
    fn bad_tables_say_what_is_wrong() {
        assert_eq!(parse(""), Err(TableError::NoNumbers));
        assert_eq!(parse("a,b\nc,d"), Err(TableError::NoNumbers));
        assert_eq!(parse("a,\"b"), Err(TableError::Quote));
        assert_eq!(parse(&"1\n".repeat(5_000)), Err(TableError::TooMany));
        assert_eq!(parse(&"1,".repeat(5_000)), Err(TableError::TooMany));
        assert_eq!(parse(&" ".repeat(2_000_000)), Err(TableError::TooLarge));
        let bad = parse("a,b\nx,1\ny,two").unwrap_err();
        assert!(matches!(
            bad,
            TableError::NotANumber {
                row: 3,
                column: 2,
                ..
            }
        ));
    }
}
