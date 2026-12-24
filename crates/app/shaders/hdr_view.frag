#version 440
// Shows an HDR picture in a window whose pixels are linear light (scRGB). Qt Quick turns every picture into
// 8 bits before the graphics card gets it, so `bytes` brings the high and the low byte of each PQ value side
// by side. In a window without HDR, only the normal picture is shown.
//
// After a change: crates/app/shaders/build.sh

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float hdr;    // 1 in a window that shows HDR
    float white;  // what the window needs for the white of text, 203 nits
    float split;  // left of it HDR, right of it the normal picture
    vec2 size;    // of the picture, in pixels
};
layout(binding = 1) uniform sampler2D bytes;
layout(binding = 2) uniform sampler2D normal;

// PQ and BT.2020 to linear BT.709, 1.0 = 203 nits
vec3 light(ivec2 at) {
    at = clamp(at, ivec2(0), ivec2(size) - 1);
    vec3 high = texelFetch(bytes, at, 0).rgb;
    vec3 low = texelFetch(bytes, at + ivec2(int(size.x), 0), 0).rgb;
    vec3 pq = (high * 255.0 * 256.0 + low * 255.0) / 65535.0;
    vec3 p = pow(pq, vec3(32.0 / 2523.0));
    vec3 nits = 10000.0 * pow(max(p - 0.8359375, 0.0) / (18.8515625 - 18.6875 * p), vec3(16384.0 / 2610.0));
    return nits / 203.0 * mat3(1.660491, -0.587641, -0.072850,
                               -0.124550, 1.132900, -0.008349,
                               -0.018151, -0.100579, 1.118730);
}

void main() {
    vec3 shown = texture(normal, qt_TexCoord0).rgb;
    if (hdr > 0.5) {
        if (qt_TexCoord0.x < split) {
            // Bytes cannot be mixed by the sampler: the four neighbours are read and mixed as light.
            vec2 at = qt_TexCoord0 * size - 0.5;
            ivec2 first = ivec2(floor(at));
            vec2 part = at - floor(at);
            shown = mix(mix(light(first), light(first + ivec2(1, 0)), part.x),
                        mix(light(first + ivec2(0, 1)), light(first + ivec2(1, 1)), part.x), part.y);
        } else {
            shown = mix(shown / 12.92, pow((shown + 0.055) / 1.055, vec3(2.4)), step(0.04045, shown));
        }
        shown *= white;
    }
    fragColor = vec4(shown, 1.0) * qt_Opacity;
}
