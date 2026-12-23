// 带圆角的纯色方块，边缘按覆盖面积淡出，慢慢移动时不会一格一格跳。
@group(0) @binding(0) var<uniform> size: vec4f;

struct V {
    @builtin(position) pos: vec4f,
    @location(0) @interpolate(flat) rect: vec4f,
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) radius: f32,
}

@vertex
fn vs(
    @builtin(vertex_index) i: u32,
    @location(0) rect: vec4f,
    @location(1) color: vec4f,
    @location(2) radius: f32,
) -> V {
    let corner = vec2f(f32(i & 1u), f32(i >> 1u));
    // 四周多画一个像素，留给淡出的边。
    let p = mix(rect.xy - 1.0, rect.zw + 1.0, corner);
    var v: V;
    v.pos = vec4f(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0.0, 1.0);
    v.rect = rect;
    v.color = color;
    v.radius = radius;
    return v;
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
    let reach = (v.rect.zw - v.rect.xy) * 0.5;
    let q = abs(v.pos.xy - (v.rect.xy + v.rect.zw) * 0.5) - reach + v.radius;
    let d = length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - v.radius;
    let a = clamp(0.5 - d, 0.0, 1.0) * v.color.a;
    return vec4f(v.color.rgb * a, a);
}
