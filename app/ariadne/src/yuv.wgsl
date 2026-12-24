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
    // 线性的三原色怎么换成 BT.709；第一行的最后一格是内容最亮有多亮（参考白是 1）。
    wide_r: vec4f,
    wide_g: vec4f,
    wide_b: vec4f,
    // 亮度曲线：0 是普通视频，1 线性，2 PQ，3 HLG；4 是颜色不用换。
    curve: u32,
    // 大于 0：画给开着 HDR 的显示器，比白亮的、比 sRGB 艳的都留着，光乘上这个数。
    lit: f32,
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

// 下面几条曲线和 specular-core 的 hdr.rs 是同一套公式。

fn from_srgb(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

fn to_srgb(c: vec3f) -> vec3f {
    return select(1.055 * pow(c, vec3f(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3f(0.0031308));
}

fn from_pq(c: vec3f) -> vec3f {
    let p = pow(c, vec3f(32.0 / 2523.0));
    let y = max(p - 0.8359375, vec3f(0.0)) / (18.8515625 - 18.6875 * p);
    return pow(y, vec3f(16384.0 / 2610.0)) * (10000.0 / 203.0);
}

fn from_hlg(c: vec3f) -> vec3f {
    let s = select((exp((c - 0.5599107) / 0.17883277) + 0.28466892) / 12.0, c * c / 3.0, c <= vec3f(0.5));
    let y = dot(s, vec3f(0.2627, 0.6780, 0.0593));
    return s * (1000.0 / 203.0) * pow(max(y, 0.0), 0.2);
}

// 比屏幕亮的部分平滑地压回来，颜色不变。
fn dim(c: vec3f, peak: f32) -> vec3f {
    let m = max(c.r, max(c.g, c.b));
    if peak <= 1.0 || m <= 0.8 { return c; }
    let t = m - 0.8;
    return c * min(0.8 + t / (1.0 + t * (5.0 - 1.0 / (peak - 0.8))), 1.0) / m;
}

fn shown(c: vec3f) -> vec3f {
    var l = c;
    switch u.curve {
        case 4u: { return c; }
        case 0u: { l = from_srgb(c); }
        case 2u: { l = from_pq(c); }
        case 3u: { l = from_hlg(c); }
        default: {}
    }
    l = vec3f(dot(u.wide_r.xyz, l), dot(u.wide_g.xyz, l), dot(u.wide_b.xyz, l));
    if u.lit > 0.0 {
        l *= u.lit;
        return sign(l) * to_srgb(abs(l));
    }
    return to_srgb(clamp(dim(max(l, vec3f(0.0)), u.wide_r.w), vec3f(0.0), vec3f(1.0)));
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
    let rgb = clamp(vec3f(dot(u.r, v), dot(u.g, v), dot(u.b, v)), vec3f(0.0), vec3f(1.0));
    return vec4f(shown(rgb), 1.0);
}
