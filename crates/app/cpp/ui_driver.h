#pragma once

#include <cstdint>
#include "rust/cxx.h"

namespace reframe_ui {
void install_log_capture();
rust::String captured_log();
void clear_log();
bool mouse(int32_t kind, double x, double y, int32_t button, int32_t mods);
bool wheel(double x, double y, double dx, double dy, int32_t mods);
bool key(int32_t kind, int32_t key, int32_t mods, rust::Str text);
bool touch(int32_t kind, int32_t id, double x, double y);
uint32_t pixel(int32_t x, int32_t y);
void settle();
void wait_ms(int32_t ms);
rust::String a11y_scan();
rust::String focus_name();
} // namespace reframe_ui
