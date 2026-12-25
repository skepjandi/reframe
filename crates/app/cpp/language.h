#pragma once

#include "rust/cxx.h"

namespace reframe_ui {
// Shows the interface in `code`: a language with a catalogue in :/i18n, "test" (every text longer and
// marked, so that one without a translation stands out), "test-rtl" (also from right to left), or "" for the
// language of the system. Returns the language that is shown.
rust::String set_language(rust::Str code);
// The languages with a catalogue, "en" first.
rust::Vec<rust::String> languages();
bool right_to_left();
// A name or message from Rust in the language of the interface, or as it is.
rust::String translated(rust::Str text);
} // namespace reframe_ui

extern "C" void reframe_language_engine(void *engine);
