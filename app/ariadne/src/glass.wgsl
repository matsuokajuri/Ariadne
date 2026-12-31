// 一块玻璃：把它底下的画面取来，一层层缩小成越来越模糊的几张，再照 rust-glass 的算法弯折、调色、
// 打光、投下影子。算法是它的原文，在 glass/rust-glass.wgsl，和这里的拼在一起编译。
//
// 这里管的是它原来不用管的：画面要先从窗口里取出来；窗口是半透明的，后面还有系统的背景；玻璃也可能
// 画在一张图层上，图层从下往上存。
struct U {
    // 窗口多大；存画面的贴图多大
    size: vec2f,
    tex_size: vec2f,
    // 光从哪边来；一个逻辑像素有几个像素；0 是全都算，2 是省着算
    light: vec2f,
    ppp: f32,
    quality: f32,
    // 窗口半透明时，后面系统的背景大约是什么颜色
    base: vec4f,
    // 画到的那张多高；是不是图层；缩小时，读的那张上一个点是几个像素
    onto: vec4f,
    glass: Glass,
    shapes: array<GShape, 8>,
}
@group(0) @binding(0) var<uniform> G: U;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var chain: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

// 从上往下数的位置
fn upright(p: vec2f) -> vec2f {
    return vec2f(p.x, select(p.y, G.onto.x - p.y, G.onto.y > 0.5));
}

// 垫上后面系统的背景
fn whole(c: vec4f) -> vec4f {
    return vec4f(c.rgb + (1.0 - c.a) * G.base.rgb, c.a);
}

// 第几层：0 是原来的画面，往后每层小一半
fn level_size(lod: f32) -> vec2f {
    return G.tex_size / exp2(lod);
}

fn level(uv: vec2f, lod: f32) -> vec4f {
    // 窗口外面没有画面，停在边上最后一个点
    let half = 0.5 * exp2(lod);
    let p = clamp(uv * G.tex_size, vec2f(half), max(G.size - half, vec2f(half))) / G.tex_size;
    if (lod >= 1.0) {
        return textureSampleLevel(chain, samp, p, lod - 1.0);
    }
    let c = whole(textureSampleLevel(scene, samp, p, 0.0));
    if (lod <= 0.0) {
        return c;
    }
    return mix(c, textureSampleLevel(chain, samp, p, 0.0), lod);
}

// 图层不能直接复制出来，画一遍，顺便正过来
@fragment
fn take(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return textureLoad(scene, vec2i(upright(at.xy)), 0);
}

// 缩小一半，中间的多算些
fn halved(at: vec2f) -> vec4f {
    let px = 1.0 / vec2f(textureDimensions(scene));
    let high = max(ceil(G.size / G.onto.z) - 0.5, vec2f(0.5));
    var c = vec4f(0.0);
    for (var i = 0; i < 5; i++) {
        let off = select(vec2f(f32(i & 1) * 2.0 - 1.0, f32(i & 2) - 1.0), vec2f(0.0), i == 4);
        c += textureSampleLevel(scene, samp, clamp(at * 2.0 + off, vec2f(0.5), high) * px, 0.0) * select(1.0, 4.0, i == 4);
    }
    return c / 8.0;
}

@fragment
fn first(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return whole(halved(at.xy));
}

@fragment
fn next(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return halved(at.xy);
}

// 从这里看过去，有多少是窗口外面透进来的
fn bare(p: vec2f) -> f32 {
    let near = level(p / G.tex_size, clamp(round(log2(1.0 + G.glass.blur * 0.75)), 0.0, 5.0)).a;
    if (G.glass.haze <= 0.0) {
        return 1.0 - near;
    }
    let wide = level(p / G.tex_size, clamp(round(log2(1.0 + G.glass.haze_radius * 0.75)), 0.0, 5.0)).a;
    return 1.0 - mix(near, wide, G.glass.haze);
}

// 透进来的照样透出去；加一点看不出的杂点，深色里才没有一圈圈的色阶
fn laid(c: vec3f, bare: f32, at: vec2f) -> vec4f {
    let grain = fract(52.9829189 * fract(dot(floor(at), vec2f(0.06711056, 0.00583715)))) - 0.5;
    return vec4f(max(c + grain / 255.0 - bare * G.base.rgb, vec3f(0.0)), 1.0 - bare);
}

// 离边远的中间一块：没有弯折、边上的光和影子，算得少得多。颜色，和底下的变化透过来几分
fn plain(p: vec2f) -> vec4f {
    let g = G.glass;
    let op = g.opacity;
    var c = sample_bg(p, g.blur);
    if (g.haze > 0.0) {
        c = mix(c, sample_haze(p, g.haze_radius), g.haze);
    }
    let l = luma(c);
    c = mix(c, colored(tone(l, g.face_lo, g.face_hi, g.face_slope), (c - vec3f(l)) * g.saturation), op);
    let through = clamp(mix(1.0, tone_rate(l, g.face_lo, g.face_hi, g.face_slope), op), 0.0, 1.0);
    if (g.glow > 0.001) {
        let q = (p - g.glow_pos) / max(g.glow_radius, 1.0);
        let w = g.glow * (0.27 + 0.73 * exp(-dot(q, q) * 1.6));
        c = mix(c, clamp((1.0 + w) * (c + 0.42 * w * (c - vec3f(luma(c)))), vec3f(0.0), vec3f(1.0)), op);
    }
    return vec4f(c, bare(p) * through);
}

fn middle(c: vec4f, p: vec2f, at: vec2f) -> vec4f {
    let under = textureLoad(scene, vec2i(p), 0);
    return mix(under, laid(c.rgb, c.a, at), smoothstep(0.0, 0.25, G.glass.opacity));
}

@fragment
fn inner(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let p = upright(spot.xy);
    return middle(plain(p), p, spot.xy);
}

// 大块的磨得很糊，先按一半大小算好，再放大贴上去
@fragment
fn small(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    return plain(spot.xy * 2.0);
}

@fragment
fn large(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let p = upright(spot.xy);
    return middle(textureSampleLevel(chain, samp, p / G.tex_size, 0.0), p, spot.xy);
}

// 外面的影子和暗线
@fragment
fn around(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let g = G.glass;
    let p = upright(spot.xy);
    return beneath(g, p, field(g.shape_start, g.shape_count, g.fuse, p));
}

@fragment
fn fs(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let g = G.glass;
    let p = upright(spot.xy);
    let f = field(g.shape_start, g.shape_count, g.fuse, p);
    let cover = edge_aa(f.d);
    var under = textureLoad(scene, vec2i(p), 0);
    if (cover < 1.0) {
        let o = beneath(g, p, f);
        under = o + under * (1.0 - o.a);
    }
    if (cover <= 0.0) {
        return under;
    }
    let c = shade(g, p, f);
    return mix(under, laid(c.rgb, bare(p) * c.a, spot.xy), cover * smoothstep(0.0, 0.25, g.opacity));
}
