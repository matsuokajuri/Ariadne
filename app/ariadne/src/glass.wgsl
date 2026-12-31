// 一块玻璃：把它底下的画面取来，磨砂、在边上弯折，再调色、打光、投下影子。
//
// 弯折、磨砂玻璃的调色和边上的光，算法和数值来自 Bilal Abdullah Gürşen 的 Liquid Glass UI
// （https://github.com/bilalgursen/liquid-glass）和它所引的几个项目，都是 MIT 许可，全文见
// licenses/liquid-glass.txt。这里改写成 WGSL，照这个程序的画法重新组织过。
//
// 除了注明的，长度都是屏幕的像素；颜色是 sRGB 编码、乘过透明度的。
struct U {
    // 左、上、宽、高
    place: vec4f,
    // 四个角：左上、右上、右下、左下
    radius: vec4f,
    // 取来的画面：左、上、右、下
    room: vec4f,
    // 染的颜色，和染多浓
    tint: vec4f,
    // 窗口半透明时，后面系统的背景大约是什么颜色；一个逻辑像素有几个像素
    base: vec4f,
    // 调色：垫高多少、斜率、弯多少、饱和度。垫高为 0 就是透明的镜片，不调
    tone: vec4f,
    // 光：边上一条、边里一片、外面一圈暗线、周围的颜色映上来多少
    light: vec4f,
    // 影子：往下多远、多软、多浓；最后是不透明度
    shade: vec4f,
    // 弯折：从边往里多宽、最多拉多远、颜色分开多少；最后是按着时底下的颜色提亮多少
    bend: vec4f,
    // 小图上的模糊：方向（一步多远）、标准差、一边取几点
    blur: vec4f,
    // 画到哪儿：多高；是不是图层，图层从下往上存；镜片中间放大多少；染的颜色跟着底下的深浅变多少
    onto: vec4f,
    // 按下的光：中心、多远、多白
    press: vec4f,
    // 小图是大图的几分之一；存大图和小图的贴图，各是几分之一
    less: vec4f,
    whole: vec4f,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var soft: texture_2d<f32>;
@group(0) @binding(3) var smooth_: sampler;

// 从上往下数的位置
fn upright(p: vec2f) -> vec2f {
    return vec2f(p.x, select(p.y, u.onto.x - p.y, u.onto.y > 0.5));
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.0, 1.0);
}

fn sharp_at(p: vec2f) -> vec4f {
    let q = clamp(p, u.room.xy + 0.5, u.room.zw - 0.5);
    return textureSampleLevel(scene, smooth_, q * u.whole.xy, 0.0);
}

fn soft_at(p: vec2f) -> vec4f {
    let k = u.less.x;
    let q = clamp(p, u.room.xy + k, u.room.zw - k) / k;
    return textureSampleLevel(soft, smooth_, q * u.whole.zw, 0.0);
}

// 图层不能直接复制出来，画一遍，顺便正过来
@fragment
fn take(@builtin(position) at: vec4f) -> @location(0) vec4f {
    return textureLoad(scene, vec2i(upright(at.xy)), 0);
}

// 缩小：一个点是原来的 4×4 或 8×8，取一次是四个点的平均
@fragment
fn shrink(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = at.xy * u.less.x;
    let half = u.less.x * 0.5;
    var sum = vec4f(0.0);
    for (var y = 1.0 - half; y < half; y += 2.0) {
        for (var x = 1.0 - half; x < half; x += 2.0) {
            sum += sharp_at(p + vec2f(x, y));
        }
    }
    return sum / (half * half);
}

// 一个方向的高斯模糊，两点并一点
@fragment
fn smear(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let size = u.whole.zw;
    let low = floor(u.room.xy / u.less.x) + 0.5;
    let high = max(low, ceil(u.room.zw / u.less.x) - 0.5);
    let k = -0.5 / (u.blur.z * u.blur.z);
    var sum = textureSampleLevel(scene, smooth_, at.xy * size, 0.0);
    var all = 1.0;
    for (var i = 1.0; i < u.blur.w; i += 2.0) {
        let a = exp(k * i * i);
        let b = exp(k * (i + 1.0) * (i + 1.0));
        let step = u.blur.xy * (i + b / (a + b));
        let one = textureSampleLevel(scene, smooth_, clamp(at.xy + step, low, high) * size, 0.0);
        let two = textureSampleLevel(scene, smooth_, clamp(at.xy - step, low, high) * size, 0.0);
        sum += (one + two) * (a + b);
        all += 2.0 * (a + b);
    }
    return sum / all;
}

// 圆角矩形：从圆角的圆心往外多远，和圆角多大
fn corner(p: vec2f) -> vec3f {
    let h = u.place.zw * 0.5;
    let left = select(u.radius.xw, u.radius.yz, p.x > 0.0);
    let r = min(select(left.x, left.y, p.y > 0.0), min(h.x, h.y));
    return vec3f(abs(p) - h + r, r);
}

// 离边多远，里面是负的
fn shape(p: vec2f) -> f32 {
    let q = corner(p);
    return length(max(q.xy, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - q.z;
}

// 往外的方向
fn outward(p: vec2f) -> vec2f {
    let q = corner(p);
    let along = select(vec2f(0.0, 1.0), vec2f(1.0, 0.0), q.x > q.y);
    let round = max(q.xy, vec2f(0.0));
    let way = select(along, round / max(length(round), 1e-6), min(q.x, q.y) > 0.0);
    return way * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0));
}

// 边上弯得最厉害，往里到 1 就平了
fn profile(t: f32) -> f32 {
    let x = clamp(t, 0.0, 1.0);
    return 1.0 - sqrt(x * (2.0 - x));
}

// 模糊过的一条边：远在里面是 0，远在外面是 1
fn gone(x: f32) -> f32 {
    let a = abs(x) * 0.70710678;
    let t = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    let t2 = t * t;
    return 0.5 * (1.0 + sign(x) * (1.0 - 1.0 / (t2 * t2)));
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// 垫上后面系统的背景
fn whole(c: vec4f) -> vec3f {
    return c.rgb + (1.0 - c.a) * u.base.rgb;
}

// 磨砂以后调色、染色。最后一个数是后面透出来的颜色变一点，这里跟着变多少
fn toned(seen: vec4f) -> vec4f {
    var c = whole(seen);
    let l = luma(c);
    let vivid = max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
    let rich = u.tone.w * (1.0 - 0.38 * smoothstep(0.12, 0.72, vivid));
    c = clamp(vec3f(u.tone.x + l * (u.tone.y - u.tone.z * l)) + (c - l) * rich, vec3f(0.0), vec3f(1.0));
    c = mix(c, clamp(u.tint.rgb * (1.0 + u.onto.w * (luma(c) - 0.5)), vec3f(0.0), vec3f(1.0)), u.tint.a);
    return vec4f(c, max(u.tone.y - 2.0 * u.tone.z * l, 0.0) * (1.0 - u.tint.a));
}

// 按着的时候从那里亮起来：底下的颜色提亮，黑的还是黑的；再盖一层很淡的白
fn pressed(c: vec3f, p: vec2f) -> vec3f {
    if (u.press.w <= 0.0) {
        return c;
    }
    let near = 1.0 - smoothstep(0.0, 1.0, distance(p, u.press.xy) / u.press.z);
    let l = clamp(luma(c), 1e-3, 1.0);
    let up = min(c * pow(l, 1.0 / (1.0 + u.bend.w * near)) / l, vec3f(1.0));
    return up + (vec3f(1.0) - up) * u.press.w * near;
}

// 后面有多少是窗口外面透进来的，照样透出去
fn laid(c: vec3f, bare: f32) -> vec4f {
    return vec4f(max(c - bare * u.base.rgb, vec3f(0.0)), 1.0 - bare);
}

// 离边远的中间一块：没有弯折、光和影子，算得少得多。不透明的时候才用
@fragment
fn inner(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let at = upright(spot.xy);
    let seen = soft_at(at);
    let c = toned(seen);
    return laid(pressed(c.rgb, at), (1.0 - seen.a) * c.a);
}

// 离边 d 的地方，影子和贴着边的一圈暗线合起来多浓
fn shaded(local: vec2f, d: f32) -> f32 {
    let unit = u.base.w;
    let far = shape(local - vec2f(0.0, u.shade.x * unit)) / (u.shade.y * unit);
    let line = u.light.z * clamp(1.5 * unit - d, 0.0, 1.0) * clamp(d + 0.5, 0.0, 1.0);
    return u.shade.w * (1.0 - (1.0 - u.shade.z * (1.0 - gone(far))) * (1.0 - line));
}

fn middle(at: vec2f) -> vec2f {
    return at - u.place.xy - u.place.zw * 0.5;
}

// 外面的影子，盖上去
@fragment
fn shade(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let local = middle(upright(spot.xy));
    return vec4f(0.0, 0.0, 0.0, shaded(local, shape(local)));
}

@fragment
fn fs(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let at = vec4f(upright(spot.xy), spot.zw);
    let unit = u.base.w;
    let opacity = u.shade.w;
    let local = middle(at.xy);
    let d = shape(local);
    let cover = clamp(0.5 - d, 0.0, 1.0);

    // 圆角外面的一点，和边上盖了一半的一圈，影子在这里一起算
    var under = textureLoad(scene, vec2i(at.xy), 0);
    if (cover < 1.0) {
        let dark = shaded(local, d);
        under = vec4f(under.rgb * (1.0 - dark), under.a + dark * (1.0 - under.a));
    }
    if (cover <= 0.0) {
        return under;
    }

    let short = min(u.place.z, u.place.w) * 0.5;
    // 从边往里多深，逻辑像素
    let deep = max(-d, 0.0) / unit;
    // 弯折和光都只在边上，里面用不到
    var n = vec2f(0.0);
    if (deep < max(u.bend.x, 12.0)) {
        n = outward(local);
    }
    let bent = profile(deep / max(u.bend.x, 0.01));
    let pull = short * u.bend.y * bent;
    let clear = u.tone.x <= 0.0;

    let seen_at = at.xy - n * pull - local * (u.onto.z / (1.0 + u.onto.z));
    var seen: vec4f;
    let apart = u.bend.z * pull;
    if (clear) {
        seen = sharp_at(seen_at);
        if (apart > 0.2) {
            // 沿着弯的方向取七处，红的偏远，蓝的偏近
            let v = n * apart;
            let a = sharp_at(seen_at + v).rgb;
            let b = sharp_at(seen_at + v * 0.6667).rgb;
            let c = sharp_at(seen_at + v * 0.3333).rgb;
            let f = sharp_at(seen_at - v * 0.3333).rgb;
            let g = sharp_at(seen_at - v * 0.6667).rgb;
            let k = sharp_at(seen_at - v).rgb;
            seen = vec4f(
                (a.r + b.r * 0.6667 + c.r * 0.3333) * 0.5,
                (b.g * 0.3333 + c.g * 0.6667 + seen.g + f.g * 0.6667 + g.g * 0.3333) / 3.0,
                (f.b * 0.3333 + g.b * 0.6667 + k.b) * 0.5,
                seen.a);
        }
    } else {
        seen = soft_at(seen_at);
        // 最外面的一圈，两边都看得到
        if (deep < 1.0) {
            let out = max(16.0 * unit, short * 0.5) * profile(deep * unit / max(16.0 * unit, short * 0.4));
            seen = mix(seen, soft_at(at.xy + n * out), 0.6 * (1.0 - deep));
        }
    }

    var c = whole(seen);
    var slope = 1.0;
    if (!clear) {
        let done = toned(seen);
        c = done.rgb;
        slope = done.a;
    }
    c = pressed(c, at.xy);

    // 光从左上方来：迎着的一边最亮，对面回一点，两侧只剩很淡的一道
    let facing = dot(n, normalize(vec2f(-0.45, -0.9)));
    let lit = 0.16 + 0.84 * abs(facing * facing * facing) * select(0.55, 1.0, facing > 0.0);
    let line = 1.0 - smoothstep(0.35, 1.35, deep);
    c += max(vec3f(1.0) - c, vec3f(0.0)) * (u.light.y * lit * max(1.0 - deep / 6.0, 0.0) + u.light.x * lit * line);

    // 周围比底下鲜亮的颜色，映在边上
    let reach = min(12.0, 0.6 * short / unit);
    if (!clear && u.light.w > 0.0 && deep < reach) {
        let wash = 1.0 - deep / reach;
        let edge = at.xy - n * d;
        let ray = n * 56.0 * unit;
        let near = 0.42 * soft_at(edge + ray * 0.33).rgb + 0.34 * soft_at(edge + ray * 0.66).rgb + 0.24 * soft_at(edge + ray).rgb;
        let more = max(near - soft_at(edge).rgb, vec3f(0.0));
        let peak = max(max(more.r, more.g), more.b);
        let hue = max(max(near.r, near.g), near.b) - min(min(near.r, near.g), near.b);
        c += max(vec3f(1.0) - c, vec3f(0.0)) * more * inverseSqrt(0.05 + peak) * smoothstep(0.008, 0.075, hue)
            * u.light.w * (0.3 * wash * wash + 0.7 * line);
    }

    return mix(under, laid(c, (1.0 - seen.a) * slope), cover * opacity);
}
