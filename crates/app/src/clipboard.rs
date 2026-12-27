//! `Clipboard`: what other programs copy and paste. Layers that are copied inside of reframe stay in the
//! session.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[namespace = "reframe_ui"]
    unsafe extern "C++" {
        include!("clipboard.h");
        fn clipboard_put_text(text: &str);
        fn clipboard_put_picture(file: &str) -> bool;
        fn clipboard_text() -> String;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        type Clipboard = super::ClipboardRust;

        #[qinvokable]
        fn put_text(self: &Clipboard, text: &QString);
        /// Puts the picture of a file there and deletes the file.
        #[qinvokable]
        fn take_picture(self: &Clipboard, file: &QString) -> bool;
        /// The text of an SVG file that is there, or `""`.
        #[qinvokable]
        fn svg(self: &Clipboard) -> QString;
        /// The text of an HTML page that is there, or `""`.
        #[qinvokable]
        fn page(self: &Clipboard) -> QString;
    }
}

use cxx_qt_lib::QString;

#[derive(Default)]
pub struct ClipboardRust;

/// Whether a text is a whole SVG file, and not only words about one.
fn is_svg(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}').trim();
    let begins = ["<svg", "<?xml", "<!--", "<!DOCTYPE svg"];
    begins.iter().any(|begin| text.starts_with(begin))
        && text.contains("<svg")
        && text.ends_with("</svg>")
}

/// Whether a text is HTML, whole or a part of a page.
fn is_page(text: &str) -> bool {
    let text = text.trim_start_matches('\u{feff}').trim();
    let named = text.strip_prefix('<').and_then(|text| text.chars().next());
    let begins = named.is_some_and(|sign| sign == '!' || sign.is_ascii_alphabetic());
    begins && text.ends_with('>') && !is_svg(text)
}

impl qobject::Clipboard {
    pub fn put_text(&self, text: &QString) {
        qobject::clipboard_put_text(&text.to_string());
    }

    pub fn take_picture(&self, file: &QString) -> bool {
        let file = file.to_string();
        let done = qobject::clipboard_put_picture(&file);
        let _ = std::fs::remove_file(file);
        done
    }

    pub fn svg(&self) -> QString {
        let text = qobject::clipboard_text();
        QString::from(if is_svg(&text) { &text } else { "" })
    }

    pub fn page(&self) -> QString {
        let text = qobject::clipboard_text();
        QString::from(if is_page(&text) { &text } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::{is_page, is_svg};

    #[test]
    fn html_is_told_from_words_and_drawings() {
        for text in [
            "<!doctype html>\n<p>Hi</p>",
            " <div>part</div>\n",
            "<h1>a</h1>",
        ] {
            assert!(is_page(text), "{text}");
        }
        for text in [
            "",
            "words",
            "a < b and c > d",
            "< 3 >",
            "<svg></svg>",
            "<p>cut",
        ] {
            assert!(!is_page(text), "{text}");
        }
    }

    #[test]
    fn only_a_whole_file_is_an_svg() {
        for text in [
            "<svg></svg>",
            " \n<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<svg width=\"1\"></svg>\n",
        ] {
            assert!(is_svg(text), "{text}");
        }
        for text in [
            "",
            "svg",
            "see <svg></svg>",
            "<svg>",
            "<?xml version=\"1.0\"?><a></a>",
        ] {
            assert!(!is_svg(text), "{text}");
        }
    }
}
