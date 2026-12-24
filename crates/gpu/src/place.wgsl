// Places one layer on the canvas and mixes it in. The formulas are those of crates/engine/src/transform.rs and
// blend.rs, which stay the reference (tests/reference.rs compares them).
//
// Pictures are plain buffers and not textures: reading is exact and one code covers bytes and half floats.

struct Layer {
    canvas: vec2<u32>,
    size: vec2<u32>,        // of the source
    crop: vec4<i32>,        // x0, y0, x1, y1
    anchor: vec2<f32>,
    origin: vec2<f32>,
    turn: vec2<f32>,        // sine, cosine
    inv_scale: vec2<f32>,
    abs_scale: vec2<f32>,
    shift: vec2<i32>,
    has_shift: u32,
    sampling: u32,          // 0 nearest, 1 bilinear, 2 bicubic
    mode: u32,              // as in BlendMode::ALL
    linear: u32,            // mix in linear light
    opacity: f32,
    ceiling: f32,           // the brightest value the format stores
    half: u32,              // half floats: two words for a pixel, else one
    first_row: u32,
};

@group(0) @binding(0) var<uniform> layer: Layer;
@group(0) @binding(1) var<storage, read> source: array<u32>;
@group(0) @binding(2) var<storage, read_write> canvas: array<u32>;

fn unpack(a: u32, b: u32) -> vec4<f32> {
    if layer.half == 1u { return vec4<f32>(unpack2x16float(a), unpack2x16float(b)); }
    return unpack4x8unorm(a);
}

fn texel(at: vec2<i32>) -> vec4<f32> {
    let p = clamp(at, layer.crop.xy, layer.crop.zw - 1);
    let i = u32(p.y) * layer.size.x + u32(p.x);
    if layer.half == 1u { return unpack(source[2u * i], source[2u * i + 1u]); }
    return unpack(source[i], 0u);
}

fn premultiplied(at: vec2<i32>) -> vec4<f32> {
    let p = texel(at);
    return vec4<f32>(p.rgb * p.a, p.a);
}

fn catmull_rom(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return vec4<f32>(-0.5 * t3 + t2 - 0.5 * t, 1.5 * t3 - 2.5 * t2 + 1.0, -1.5 * t3 + 2.0 * t2 + 0.5 * t, 0.5 * t3 - 0.5 * t2);
}

fn stored(colour: vec3<f32>, alpha: f32) -> vec4<f32> {
    return vec4<f32>(clamp(colour, vec3<f32>(0.0), vec3<f32>(layer.ceiling)), clamp(alpha, 0.0, 1.0));
}

// The layer's pixel at a canvas pixel, straight alpha.
fn layer_pixel(pixel: vec2<u32>) -> vec4<f32> {
    if layer.has_shift == 1u {
        let at = vec2<i32>(pixel) + layer.shift;
        if all(at >= layer.crop.xy) && all(at < layer.crop.zw) { return texel(at); }
        return vec4<f32>(0.0);
    }
    let q = vec2<f32>(pixel) + 0.5 - layer.origin;
    let turned = vec2<f32>(layer.turn.y * q.x + layer.turn.x * q.y, -layer.turn.x * q.x + layer.turn.y * q.y);
    let low = vec2<f32>(layer.crop.xy);
    let high = vec2<f32>(layer.crop.zw);
    let at = low + layer.anchor + turned * layer.inv_scale;
    if layer.sampling == 0u {
        if all(at >= low) && all(at < high) { return texel(vec2<i32>(floor(at))); }
        return vec4<f32>(0.0);
    }
    let cover = clamp(min(at - low, high - at) * layer.abs_scale + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let coverage = cover.x * cover.y;
    if coverage <= 0.0 { return vec4<f32>(0.0); }
    let first = floor(at - 0.5);
    let part = at - 0.5 - first;
    let i = vec2<i32>(first);
    var sum = vec4<f32>(0.0);
    if layer.sampling == 1u {
        let top = mix(premultiplied(i), premultiplied(i + vec2<i32>(1, 0)), part.x);
        let bottom = mix(premultiplied(i + vec2<i32>(0, 1)), premultiplied(i + vec2<i32>(1, 1)), part.x);
        sum = mix(top, bottom, part.y);
    } else {
        let wx = catmull_rom(part.x);
        let wy = catmull_rom(part.y);
        for (var y = 0; y < 4; y++) {
            for (var x = 0; x < 4; x++) {
                sum += premultiplied(i + vec2<i32>(x - 1, y - 1)) * (wx[x] * wy[y]);
            }
        }
        sum.a = clamp(sum.a, 0.0, 1.0);
        sum = vec4<f32>(clamp(sum.rgb, vec3<f32>(0.0), vec3<f32>(sum.a * layer.ceiling)), sum.a);
    }
    sum *= coverage;
    if sum.a <= 0.0 { return vec4<f32>(0.0); }
    return stored(sum.rgb / sum.a, sum.a);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}
fn to_encoded(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

fn lum(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.3, 0.59, 0.11)); }
fn sat(c: vec3<f32>) -> f32 { return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)); }
fn set_lum(c: vec3<f32>, l: f32) -> vec3<f32> {
    let moved = c + (l - lum(c));
    let m = lum(moved);
    let n = min(moved.r, min(moved.g, moved.b));
    let x = max(moved.r, max(moved.g, moved.b));
    var out = moved;
    if n < 0.0 { out = m + (out - m) * m / (m - n); }
    if x > 1.0 { out = m + (out - m) * (1.0 - m) / (x - m); }
    return out;
}
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
    let n = min(c.r, min(c.g, c.b));
    let x = max(c.r, max(c.g, c.b));
    if x <= n { return vec3<f32>(0.0); }
    return (c - n) * s / (x - n);
}

fn hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return b * 2.0 * s; }
    let t = 2.0 * s - 1.0;
    return b + t - b * t;
}
fn soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 { return b - (1.0 - 2.0 * s) * b * (1.0 - b); }
    var d = sqrt(b);
    if b <= 0.25 { d = ((16.0 * b - 12.0) * b + 4.0) * b; }
    return b + (2.0 * s - 1.0) * (d - b);
}
fn separable(mode: u32, b: f32, s: f32) -> f32 {
    switch mode {
        case 1u: { return b * s; }
        case 2u: { return b + s - b * s; }
        case 3u: { return hard_light(s, b); }
        case 4u: { return min(b, s); }
        case 5u: { return max(b, s); }
        case 6u: {
            if b == 0.0 { return 0.0; }
            if s >= 1.0 { return 1.0; }
            return min(b / (1.0 - s), 1.0);
        }
        case 7u: {
            if b >= 1.0 { return 1.0; }
            if s <= 0.0 { return 0.0; }
            return 1.0 - min((1.0 - b) / s, 1.0);
        }
        case 8u: { return hard_light(b, s); }
        case 9u: { return soft_light(b, s); }
        case 10u: { return abs(b - s); }
        case 11u: { return b + s - 2.0 * b * s; }
        case 12u: { return min(b + s, 1.0); }
        default: { return s; }
    }
}
fn blend(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    switch mode {
        case 0u: { return s; }
        case 13u: { return set_lum(set_sat(s, sat(b)), lum(b)); }
        case 14u: { return set_lum(set_sat(b, sat(s)), lum(b)); }
        case 15u: { return set_lum(s, lum(b)); }
        case 16u: { return set_lum(b, lum(s)); }
        default: { return vec3<f32>(separable(mode, b.r, s.r), separable(mode, b.g, s.g), separable(mode, b.b, s.b)); }
    }
}
// Colours above white: see blend_highlights in blend.rs.
fn blend_bright(mode: u32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    let brightest = max(1.0, max(max(b.r, max(b.g, b.b)), max(s.r, max(s.g, s.b))));
    if brightest <= 1.0 { return blend(mode, b, s); }
    if mode == 1u { return b * s; }
    if mode == 12u { return b + s; }
    return blend(mode, b / brightest, s / brightest) * brightest;
}

@compute @workgroup_size(8, 8)
fn place(@builtin(global_invocation_id) id: vec3<u32>) {
    let pixel = vec2<u32>(id.x, id.y + layer.first_row);
    if any(pixel >= layer.canvas) { return; }
    let src = layer_pixel(pixel);
    let a_s = src.a * layer.opacity;
    if a_s <= 0.0 { return; }
    let i = pixel.y * layer.canvas.x + pixel.x;
    var dst: vec4<f32>;
    if layer.half == 1u { dst = unpack(canvas[2u * i], canvas[2u * i + 1u]); } else { dst = unpack(canvas[i], 0u); }
    var out = src;
    if !(layer.mode == 0u && a_s >= 1.0) {
        let a_r = a_s + dst.a * (1.0 - a_s);
        var b = dst.rgb;
        var s = src.rgb;
        if layer.linear == 1u {
            b = to_linear(b);
            s = to_linear(s);
        }
        var blended = s;
        if dst.a > 0.0 && layer.mode != 0u {
            if layer.ceiling > 1.0 { blended = blend_bright(layer.mode, b, s); } else { blended = blend(layer.mode, b, s); }
        }
        let k = a_s / a_r;
        var mixed = (1.0 - k) * b + k * ((1.0 - dst.a) * s + dst.a * blended);
        if layer.linear == 1u { mixed = to_encoded(clamp(mixed, vec3<f32>(0.0), vec3<f32>(layer.ceiling))); }
        out = stored(mixed, a_r);
    }
    if layer.half == 1u {
        canvas[2u * i] = pack2x16float(out.rg);
        canvas[2u * i + 1u] = pack2x16float(out.ba);
    } else {
        canvas[i] = pack4x8unorm(out);
    }
}
