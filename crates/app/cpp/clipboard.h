#pragma once

#include "rust/cxx.h"

namespace reframe_ui {
void clipboard_put_text(rust::Str text);
// Puts the picture of a file there; false when it cannot be read.
bool clipboard_put_picture(rust::Str file);
rust::String clipboard_text();
} // namespace reframe_ui
