//! SPDX licence expressions: which licences a component is used under, and their texts.

use std::path::{Path, PathBuf};

/// The licences to follow for `expression`: for a choice (`OR`, or the old `/`) the first
/// alternative whose licences are all allowed, for `AND` every part. `WITH` stays attached:
/// `Apache-2.0 WITH LLVM-exception`. `None` when nothing allowed is on offer.
pub fn choose(expression: &str, allowed: &dyn Fn(&str) -> bool) -> Option<Vec<String>> {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let mut parser = Parser {
        words: &words,
        allowed,
    };
    let mut licences = parser.any()?;
    if !parser.words.is_empty() {
        return None;
    }
    licences.dedup();
    Some(licences)
}

/// The outer `Option` is a syntax error, the inner one "not allowed".
struct Parser<'a> {
    words: &'a [&'a str],
    allowed: &'a dyn Fn(&str) -> bool,
}

impl Parser<'_> {
    fn next_is(&mut self, word: &str) -> bool {
        let found = self
            .words
            .first()
            .is_some_and(|w| w.eq_ignore_ascii_case(word));
        if found {
            self.words = &self.words[1..];
        }
        found
    }

    fn any(&mut self) -> Option<Vec<String>> {
        self.choice().flatten()
    }

    fn choice(&mut self) -> Option<Option<Vec<String>>> {
        let mut best = self.all()?;
        while self.next_is("OR") {
            let other = self.all()?;
            best = best.or(other);
        }
        Some(best)
    }

    fn all(&mut self) -> Option<Option<Vec<String>>> {
        let mut parts = self.one()?;
        while self.next_is("AND") {
            let more = self.one()?;
            parts = parts.zip(more).map(|(mut a, b)| {
                a.extend(b);
                a
            });
        }
        Some(parts)
    }

    fn one(&mut self) -> Option<Option<Vec<String>>> {
        if self.next_is("(") {
            let inner = self.choice()?;
            return self.next_is(")").then_some(inner);
        }
        let (first, rest) = self.words.split_first()?;
        if ["OR", "AND", "WITH", "(", ")"].contains(first) {
            return None;
        }
        self.words = rest;
        let mut id = (*first).to_owned();
        if self.next_is("WITH") {
            let (exception, rest) = self.words.split_first()?;
            self.words = rest;
            id = format!("{id} WITH {exception}");
        }
        Some((self.allowed)(&id).then(|| vec![id]))
    }
}

/// The canonical texts of `licence` in `folder`, for a component that ships none of its own.
/// `Err` names the text that is missing.
pub fn texts(licence: &str, folder: &Path) -> Result<Vec<PathBuf>, String> {
    licence
        .split(" WITH ")
        .map(|id| {
            let path = folder.join(format!("{id}.txt"));
            if path.is_file() {
                Ok(path)
            } else {
                Err(format!("there is no text for {id} in crates/xtask/spdx"))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(expression: &str) -> Option<String> {
        let allowed = |id: &str| {
            [
                "MIT",
                "Apache-2.0",
                "Zlib",
                "Unicode-3.0",
                "Apache-2.0 WITH LLVM-exception",
            ]
            .contains(&id)
        };
        choose(expression, &allowed).map(|licences| licences.join("+"))
    }

    #[test]
    fn the_first_allowed_alternative_is_taken_and_every_and_part_kept() {
        for (expression, expected) in [
            ("MIT", "MIT"),
            ("MIT OR Apache-2.0", "MIT"),
            ("MIT/Apache-2.0", "MIT"),
            ("MIT / Apache-2.0", "MIT"),
            ("GPL-2.0-only OR Apache-2.0", "Apache-2.0"),
            ("BlueOak-1.0.0 OR Zlib", "Zlib"),
            ("(MIT OR Apache-2.0) AND Unicode-3.0", "MIT+Unicode-3.0"),
            ("GPL-3.0 AND MIT OR Zlib", "Zlib"),
            (
                "Apache-2.0 WITH LLVM-exception OR MIT",
                "Apache-2.0 WITH LLVM-exception",
            ),
            ("((MIT))", "MIT"),
        ] {
            assert_eq!(
                chosen(expression).as_deref(),
                Some(expected),
                "{expression}"
            );
        }
    }

    #[test]
    fn nothing_allowed_or_nothing_sensible_gives_nothing() {
        for expression in [
            "GPL-3.0-only",
            "MIT AND GPL-3.0-only",
            "",
            "OR",
            "MIT OR",
            "MIT AND",
            "(MIT",
            "MIT)",
            "MIT Apache-2.0",
            "Apache-2.0 WITH",
            "Apache-2.0 WITH Classpath-exception-2.0",
        ] {
            assert_eq!(chosen(expression), None, "{expression}");
        }
    }

    #[test]
    fn texts_need_both_the_licence_and_its_exception() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("spdx");
        let found = texts("Apache-2.0 WITH LLVM-exception", &folder).unwrap();
        assert_eq!(found.len(), 2);
        assert!(texts("Beerware", &folder).unwrap_err().contains("Beerware"));
    }
}
