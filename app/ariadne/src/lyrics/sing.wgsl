// 歌词的一块块字：图里只有深浅，颜色在这里上。从 `inks[0]` 到 `inks[1]` 横着渐变，
// 是唱过的和没唱的；光有远近两层，两种颜色各归一层。
struct Screen {
    size: vec2f,
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(1) @binding(0) var sheet: texture_2d<f32>;
@group(1) @binding(1) var near: sampler;

struct V {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
    @location(1) along: f32,
    @location(2) @interpolate(flat) from_ink: vec4f,
    @location(3) @interpolate(flat) to_ink: vec4f,
    @location(4) @interpolate(flat) light: f32,
}

@vertex
fn vs(
    @builtin(vertex_index) i: u32,
    @location(0) place: vec4f,
    @location(1) uv: vec4f,
    @location(2) from_ink: vec4f,
    @location(3) to_ink: vec4f,
    @location(4) along: vec2f,
    @location(5) light: f32,
) -> V {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    let p = mix(place.xy, place.zw, corner);
    var v: V;
    v.pos = vec4f(p.x / screen.size.x * 2.0 - 1.0, 1.0 - p.y / screen.size.y * 2.0, 0.0, 1.0);
    v.uv = mix(uv.xy, uv.zw, corner);
    v.along = mix(along.x, along.y, corner.x);
    v.from_ink = from_ink;
    v.to_ink = to_ink;
    v.light = light;
    return v;
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
    let seen = textureSampleLevel(sheet, near, v.uv, 0.0);
    let t = clamp(v.along, 0.0, 1.0);
    if v.light > 0.0 {
        // 光：远的在下面，近的盖在上面，唱到哪儿照到哪儿。
        let far = seen.r * v.from_ink.a;
        let close = seen.g * v.to_ink.a;
        let rgb = v.to_ink.rgb * close + v.from_ink.rgb * far * (1.0 - close);
        return vec4f(rgb, close + far * (1.0 - close)) * (1.0 - t) * v.light;
    }
    let ink = mix(v.from_ink, v.to_ink, t);
    let a = ink.a * seen.r;
    return vec4f(ink.rgb * a, a);
}

// 一整行先单独画好再一起变淡，不然影子、描边会透过字；唱过的和没唱的可以浓淡不同。
@fragment
fn fs_group(v: V) -> @location(0) vec4f {
    let t = clamp(v.along, 0.0, 1.0);
    return textureLoad(sheet, vec2i(v.pos.xy), 0) * mix(v.from_ink.a, v.to_ink.a, t);
}

// 不在唱的句子是模糊的：先横着一遍，再竖着一遍，竖的那遍同时变淡。`light` 是高斯的半径，几个像素。
fn blurred(v: V, way: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(sheet));
    let k = -0.5 / (v.light * v.light);
    var sum = textureSampleLevel(sheet, near, v.pos.xy / size, 0.0);
    var all = 1.0;
    for (var i = 1.0; i <= ceil(v.light * 3.0); i += 2.0) {
        // 取两个像素中间的一点，一次顶两次。
        let a = exp(k * i * i);
        let b = exp(k * (i + 1.0) * (i + 1.0));
        let d = (i + b / (a + b)) * way;
        let one = textureSampleLevel(sheet, near, (v.pos.xy + d) / size, 0.0);
        let two = textureSampleLevel(sheet, near, (v.pos.xy - d) / size, 0.0);
        sum += (one + two) * (a + b);
        all += 2.0 * (a + b);
    }
    return sum / all;
}

@fragment
fn fs_across(v: V) -> @location(0) vec4f {
    return blurred(v, vec2f(1.0, 0.0));
}

@fragment
fn fs_down(v: V) -> @location(0) vec4f {
    return blurred(v, vec2f(0.0, 1.0)) * v.from_ink.a;
}

// 最后一遍：界面要的是没有乘过透明度的颜色。
@group(0) @binding(0) var whole: texture_2d<f32>;

@vertex
fn vs_whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32(i & 1u), f32(i >> 1u)) * 4.0 - 1.0;
    return vec4f(p, 0.0, 1.0);
}

@fragment
fn fs_whole(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let c = textureLoad(whole, vec2i(at.xy), 0);
    return vec4f(c.rgb / max(c.a, 0.001), c.a);
}
