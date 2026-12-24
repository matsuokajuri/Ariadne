// 界面画好的一帧（sRGB 编码，可以超出 0 到 1）换算成显示器要的数值。
struct U {
    // 0 是 HDR，1 是矩阵加曲线，2 是三维表，3 是照原样。
    mode: u32,
    // HDR：界面的白在输出里是多少；屏幕最亮、内容最亮是白的几倍。
    scale: f32,
    room: f32,
    most: f32,
    r: vec4f,
    g: vec4f,
    b: vec4f,
    // 表的边长。
    size: f32,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var table: texture_3d<f32>;
@group(0) @binding(3) var smooth_: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

fn light(c: vec3f) -> vec3f {
    let a = abs(c);
    return sign(c) * select(pow((a + 0.055) / 1.055, vec3f(2.4)), a / 12.92, a <= vec3f(0.04045));
}

fn encode(c: vec3f) -> vec3f {
    let v = clamp(c, vec3f(0.0), vec3f(1.0));
    return select(1.055 * pow(v, vec3f(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3f(0.0031308));
}

// 比屏幕最亮还亮的部分平滑地压回来，颜色不变；不比界面的白亮的都不动。
fn dim(c: vec3f) -> vec3f {
    let m = max(c.r, max(c.g, c.b));
    let k = max(1.0, 0.75 * u.room);
    if m <= k { return c; }
    var to = min(m, u.room);
    if u.most > u.room {
        let wide = u.most - k;
        let s = max(u.room - k, 1e-4) / wide;
        let x = (m - k) / wide;
        to = k + wide * min(x / (1.0 + x * (1.0 / s - 1.0)), s);
    }
    return c * to / m;
}

// 查表时取像素的正中间。
fn at(v: vec3f) -> vec3f {
    return (v * (u.size - 1.0) + 0.5) / u.size;
}

// 8 位的屏幕上，深浅慢慢变的地方不出现一道道的。
fn grain(p: vec2f) -> f32 {
    return (fract(52.9829189 * fract(dot(p, vec2f(0.06711056, 0.00583715)))) - 0.5) / 255.0;
}

@fragment
fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let c = textureLoad(scene, vec2i(pos.xy), 0);
    let a = clamp(c.a, 0.0, 1.0);
    if a <= 0.0 { return vec4f(0.0); }
    // 颜色乘过不透明度，除回来再换算。
    let v = c.rgb / a;
    switch u.mode {
        case 0u: { return vec4f(dim(light(v)) * u.scale * a, a); }
        case 1u: {
            let l = light(v);
            let d = at(encode(vec3f(dot(u.r.xyz, l), dot(u.g.xyz, l), dot(u.b.xyz, l))));
            let o = vec3f(
                textureSampleLevel(table, smooth_, vec3f(d.x, 0.5, 0.5), 0.0).r,
                textureSampleLevel(table, smooth_, vec3f(d.y, 0.5, 0.5), 0.0).g,
                textureSampleLevel(table, smooth_, vec3f(d.z, 0.5, 0.5), 0.0).b,
            );
            return vec4f(clamp(o + grain(pos.xy), vec3f(0.0), vec3f(1.0)) * a, a);
        }
        case 2u: {
            let d = at(clamp(v, vec3f(0.0), vec3f(1.0)));
            let o = textureSampleLevel(table, smooth_, d, 0.0).rgb;
            return vec4f(clamp(o + grain(pos.xy), vec3f(0.0), vec3f(1.0)) * a, a);
        }
        default: { return vec4f(clamp(v, vec3f(0.0), vec3f(1.0)) * a, a); }
    }
}
