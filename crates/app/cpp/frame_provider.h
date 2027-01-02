// The Qt side of the QML image providers (`image://frames/...`, `image://thumbs/...` and the others).
// The pictures themselves come from Rust through the two C functions declared first.
#pragma once

#include <cstddef>
#include <cstdint>

extern "C" {

// Implemented in Rust (src/providers.rs). Looks the image `id` ("frames/12", "thumbs/clip/...",
// "waveforms/clip/...") up and hands back RGBA8 pixels in a buffer that Rust owns until `reframe_provider_free`.
// Returns 0 on success.
int reframe_provider_image(const char* id, size_t id_len, uint32_t* width, uint32_t* height,
                           uint8_t** data, size_t* len);
void reframe_provider_free(uint8_t* data, size_t len);

// Implemented in C++ (cpp/frame_provider.cpp).
// Adds the image providers to a QQmlApplicationEngine (passed as void*). The application must exist.
void reframe_register_image_providers(void* engine);

}  // extern "C"
