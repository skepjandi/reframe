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
// Where Qt keeps the settings of this app. Its name comes from `program`, the path it was started with, or from
// the bundle, so this makes an application for a moment: only for a process that opens no window.
rust::String settings_folder(rust::Str program);
} // namespace reframe_ui

extern "C" void reframe_language_engine(void *engine);
