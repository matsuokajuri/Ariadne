// 线性光转成屏幕上的 sRGB；底子透明，窗口的背景透得出来。

@group(0) @binding(0) var scene: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn encode(c: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, c * 12.92, c <= vec3<f32>(0.0031308));
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(scene, vec2<i32>(at.xy), 0);
    let a = clamp(c.a, 0.0, 1.0);
    // 颜色乘过不透明度，除回来再转，边缘才不会发黑。
    let rgb = clamp(c.rgb / max(a, 1e-4), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(encode(rgb) * a, a);
}
