// 视频画面：Y、Cb、Cr 三个平面在显卡上转成 RGB，并按方向转正。
struct U {
    // 每个颜色通道一行：Y、Cb、Cr 的系数和偏移（输入是平面里的整数值）。
    r: vec4f,
    g: vec4f,
    b: vec4f,
    // 存储的宽高，色度的横纵缩小倍数。
    size: vec2f,
    div: vec2f,
    // 色度采样点相对亮度的位置，顺时针转几个 90 度，是否先左右翻转。
    site: vec2f,
    turn: u32,
    flip: u32,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var ty: texture_2d<u32>;
@group(0) @binding(2) var tu: texture_2d<u32>;
@group(0) @binding(3) var tv: texture_2d<u32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

fn chroma(t: texture_2d<u32>, c: vec2f) -> f32 {
    let hi = vec2i(textureDimensions(t)) - 1;
    let f = floor(c);
    let w = c - f;
    let i = vec2i(f);
    let a = f32(textureLoad(t, clamp(i, vec2i(0), hi), 0).r);
    let b = f32(textureLoad(t, clamp(i + vec2i(1, 0), vec2i(0), hi), 0).r);
    let d = f32(textureLoad(t, clamp(i + vec2i(0, 1), vec2i(0), hi), 0).r);
    let e = f32(textureLoad(t, clamp(i + vec2i(1, 1), vec2i(0), hi), 0).r);
    return mix(mix(a, b, w.x), mix(d, e, w.x), w.y);
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let d = floor(pos.xy);
    var s = d;
    if u.turn == 1u { s = vec2f(d.y, u.size.y - 1.0 - d.x); }
    if u.turn == 2u { s = u.size - 1.0 - d; }
    if u.turn == 3u { s = vec2f(u.size.x - 1.0 - d.y, d.x); }
    if u.flip == 1u { s.x = u.size.x - 1.0 - s.x; }
    let c = (s - u.site) / u.div;
    let v = vec4f(f32(textureLoad(ty, vec2i(s), 0).r), chroma(tu, c), chroma(tv, c), 1.0);
    return vec4f(clamp(vec3f(dot(u.r, v), dot(u.g, v), dot(u.b, v)), vec3f(0.0), vec3f(1.0)), 1.0);
}
