// 一块玻璃：把它底下的画面取来，在边上弯折、放大、磨砂，再染色、打光、投下影子。
//
// 弯折、磨砂玻璃的调色和各处的光，算法和数值来自 Bilal Abdullah Gürşen 的 Liquid Glass UI
// （https://github.com/bilalgursen/liquid-glass）和它所引的几个项目，都是 MIT 许可，全文见
// licenses/liquid-glass.txt。这里改写成 WGSL，照这个程序的画法重新组织过。
//
// 除了注明的，长度都是屏幕的像素；颜色是 sRGB 编码、乘过透明度的。
struct U {
    // 左、上、宽、高
    place: vec4f,
    // 圆角；圆角是不是慢慢弯进直边的那种
    radius: vec4f,
    // 取来的画面：左、上、右、下
    room: vec4f,
    // 染的颜色，和染多浓
    tint: vec4f,
    // 窗口半透明时，后面系统的背景大约是什么颜色；一个逻辑像素有几个像素
    base: vec4f,
    // 只磨砂的玻璃怎样调色：垫高多少、斜率、弯多少、饱和度。垫高为 0 就不调
    tone: vec4f,
    // 板子的边：一条光、里面一片光、外面一圈暗线；最后是周围的颜色映上来多少
    frame: vec4f,
    // 板子的影子：往下多远、多软、多浓；最后是不透明度
    shade: vec4f,
    // 一个单位有几个像素（整片玻璃最窄的一边是 120）；斜面多宽、弯折的一圈多宽、最多弯多远
    optic: vec4f,
    // 往里弯得多快、颜色分开几分之几、中间放大多少、染的颜色到了边上淡多少
    bend: vec4f,
    // 光：边上一条、里面的暗、上面的反光、底下聚起来的
    light: vec4f,
    // 控件的影子：多浓、多软、往下多远
    fall: vec4f,
    // 磨砂的占几分之几、饱和度、映多少周围的颜色、边上能映多远
    frost: vec4f,
    // 按下的光：中心、多远、多白
    press: vec4f,
    // 按下时底下亮起来：多远、多亮、漏到外面多少、最亮到多亮，再亮上面的白字就看不清了
    glow: vec4f,
    // 小图上的模糊：方向（一步多远）、标准差、一边取几点
    blur: vec4f,
    // 画到哪儿：多高；是不是图层，图层从下往上存
    onto: vec4f,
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

// 慢慢弯进直边的圆角：中间一段还是圆弧，两头伸到 (1 + s) 倍圆角那么远。
// 给出从圆心数的半径是圆角的几倍，和它的斜率
fn turning(s: f32, psi: f32) -> vec2f {
    let start = 1.5707963 - 0.7853982 * s;
    if (s < 1e-3 || psi <= start) {
        return vec2f(1.0, 0.0);
    }
    let span = 1.5707963 + atan(s) - start;
    let root = sqrt(1.0 + s * s);
    let m = s * root * span;
    let k1 = s * s * (-0.76417 + s * (0.00658 + s * (1.63745 - 0.77474 * s)));
    let k2 = s * s * (0.29963 + s * (-0.15395 + s * (0.60184 + 0.57503 * s)));
    let t = clamp((psi - start) / span, 0.0, 1.0);
    let v = 1.0 - t;
    let bump = t * t * v * v;
    let bumps = 2.0 * t * v * v - 2.0 * t * t * v;
    let at = 1.0 + t * t * ((3.0 - 2.0 * t) * (root - 1.0) + (t - 1.0) * m) + k1 * bump + k2 * bump * t;
    let slope = t * (6.0 * v * (root - 1.0) + (3.0 * t - 2.0) * m) + k1 * bumps + k2 * (bumps * t + bump);
    return vec2f(at, slope / span);
}

// 离边多远，里面是负的
fn shape(p: vec2f) -> f32 {
    let h = u.place.zw * 0.5;
    let r = min(u.radius.x, min(h.x, h.y));
    let q = abs(p) - h + r;
    let edge = max(q.x, q.y) - r;
    if (u.radius.y < 0.5) {
        return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - r;
    }
    if (r < 1e-3) {
        return edge;
    }
    // 两个方向伸得一样远：高刚好是两个圆角的胶囊，两头还是半圆，不会一边扁一边圆
    let s = vec2f(clamp(min(h.x, h.y) / r - 1.0, 0.0, 0.8125));
    let span = length(q);
    if (span < 1e-4 || q.y < -s.y * q.x || q.x < -s.x * q.y) {
        return edge;
    }
    let phi = atan2(q.y, q.x);
    let top = phi > 0.7853982;
    let turn = turning(select(s.y, s.x, top), select(1.5707963 - phi, phi, top));
    let slope = turn.y / turn.x;
    return max((span - r * turn.x) * inverseSqrt(1.0 + slope * slope), edge);
}

// 斜面有多高：边上是 0，往里到 1 就平了
fn raised(d: f32) -> f32 {
    let t = pow(clamp(-d / u.optic.y, 0.0, 1.0), 0.7142857);
    return sqrt(1.0 - (1.0 - t) * (1.0 - t));
}

// 模糊过的一条边：远在里面是 0，远在外面是 1
fn gone(x: f32) -> f32 {
    let a = abs(x) * 0.70710678;
    let t = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    let t2 = t * t;
    return 0.5 * (1.0 + sign(x) * (1.0 - 1.0 / (t2 * t2)));
}

// 贴着边的一条细线，往 d 变大的一边淡出。`d` 和 `width` 是逻辑像素
fn within(d: f32, px: f32) -> f32 {
    return 1.0 - smoothstep(-0.8 * px, 0.8 * px, d);
}
fn line(d: f32, width: f32, px: f32) -> f32 {
    let sum = 7.0 * (within(d - width * 0.173, px) + within(d - width * 0.827, px)) + 16.0 * within(d - width * 0.5, px);
    return max(sum / 30.0 - within(d, px), 0.0);
}

fn luma(c: vec3f) -> f32 {
    return dot(c, vec3f(0.2126, 0.7152, 0.0722));
}

// 线性光里变暗这么多，在 sRGB 编码上是多少
fn dim(k: f32) -> f32 {
    return pow(clamp(k, 0.0, 1.0), 0.4545455);
}

// 垫上后面系统的背景
fn whole(c: vec4f) -> vec3f {
    return c.rgb + (1.0 - c.a) * u.base.rgb;
}

// 只磨砂的：调色、染色。最后一个数是后面透出来的颜色变一点，这里跟着变多少
fn toned(c: vec3f) -> vec4f {
    let l = luma(c);
    let vivid = max(max(c.r, c.g), c.b) - min(min(c.r, c.g), c.b);
    let rich = u.tone.w * (1.0 - 0.38 * smoothstep(0.12, 0.72, vivid));
    let v = clamp(vec3f(u.tone.x + l * (u.tone.y - u.tone.z * l)) + (c - l) * rich, vec3f(0.0), vec3f(1.0));
    return vec4f(v, max(u.tone.y - 2.0 * u.tone.z * l, 0.0));
}

// 看见的颜色染好；第四个数和 `toned` 的一样。`thin` 是边上淡掉的几分之几
fn dyed(seen: vec3f, thin: f32) -> vec4f {
    var c = vec4f(seen, 1.0);
    if (u.tone.x > 0.0) {
        c = toned(seen);
    } else if (u.frost.y != 1.0) {
        c = vec4f(max(mix(vec3f(luma(seen)), seen, u.frost.y), vec3f(0.0)), 1.0);
    }
    let a = u.tint.a * (1.0 - thin);
    return vec4f(mix(c.rgb, u.tint.rgb, a), c.a * (1.0 - a));
}

// 按着的时候从那里亮起来：底下的颜色提亮，黑的还是黑的；再盖一层很淡的白
fn pressed(c: vec3f, p: vec2f) -> vec3f {
    var lit = c;
    let away = p - u.press.xy;
    if (u.glow.y > 0.0) {
        let g = away / u.glow.x;
        let l = clamp(luma(c), 1e-4, 1.0);
        lit = c * min(pow(l, 1.0 / (1.0 + u.glow.y * exp(-dot(g, g)))), max(l, u.glow.w)) / l;
    }
    if (u.press.w > 0.0) {
        lit = mix(lit, vec3f(1.0), u.press.w * max(1.0 - length(away) / u.press.z, 0.0));
    }
    return min(lit, vec3f(1.0));
}

// 后面有多少是窗口外面透进来的，照样透出去
fn laid(c: vec3f, bare: f32) -> vec4f {
    return vec4f(max(c - bare * u.base.rgb, vec3f(0.0)), 1.0 - bare);
}

// 离边远的中间一块：没有弯折、边上的光和影子，算得少得多。只有板子才用，不透明的时候才用
@fragment
fn inner(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let at = upright(spot.xy);
    var seen = soft_at(at);
    if (u.frost.x < 1.0) {
        seen = mix(sharp_at(at), seen, u.frost.x);
    }
    let c = dyed(whole(seen), 0.0);
    return laid(pressed(c.rgb, at), (1.0 - seen.a) * c.a);
}

fn middle(at: vec2f) -> vec2f {
    return at - u.place.xy - u.place.zw * 0.5;
}

// 外面的影子、暗线和漏出来的光，盖在这一点上：颜色和不透明度，乘过透明度的
fn outside(at: vec2f, local: vec2f, d: f32) -> vec4f {
    let unit = u.base.w;
    let s = u.optic.x;
    var dark = 0.0;
    if (u.fall.x > 0.0) {
        // 控件的影子只在下面，紧贴着
        let fade = smoothstep(-0.1, 0.9, local.y / (u.place.w * 0.5)) * 0.92 + 0.08;
        let off = smoothstep(-4.0 * s, 14.0 * s, d);
        let near = 1.0 - smoothstep(-6.0 * s, u.fall.y, shape(local - vec2f(0.0, u.fall.z)));
        let far = 1.0 - smoothstep(-10.0 * s, u.fall.y * 1.5, shape(local - vec2f(0.0, u.fall.z * 1.6)));
        dark = 1.0 - dim(1.0 - min((near + far) * u.fall.x * fade * off, 0.85));
    }
    if (u.shade.z > 0.0) {
        dark = 1.0 - (1.0 - dark) * (1.0 - u.shade.z * (1.0 - gone(shape(local - vec2f(0.0, u.shade.x * unit)) / (u.shade.y * unit))));
    }
    if (u.frame.z > 0.0 && d < 2.5 * unit) {
        let flank = 1.0 - abs(local.y) / (u.place.w * 0.5);
        dark = 1.0 - (1.0 - dark) * (1.0 - line(d / unit, 0.85, 1.0 / unit) * u.frame.z * (0.35 + 0.65 * flank));
    }
    if (u.glow.y * u.glow.z <= 0.0) {
        return vec4f(0.0, 0.0, 0.0, dark * u.shade.w);
    }
    // 光漏出来，照亮旁边的内容
    let g = (at - u.press.xy) / u.glow.x;
    let far = max(d, 0.0) / unit;
    let more = u.glow.y * u.glow.z * exp(-dot(g, g) - far / 28.0) * (1.0 - smoothstep(30.0, 58.0, far)) * u.shade.w;
    let page = textureLoad(scene, vec2i(at), 0);
    let c = whole(page);
    let l = clamp(luma(c), 0.02, 1.0);
    let add = min(c * (min(pow(l, 1.0 / (1.0 + more)), max(l, u.glow.w)) / l - 1.0), vec3f(1.0) - c);
    let a = max(max(add.r, add.g), add.b);
    // 和影子一样是盖上去的：先暗下来，再加上这点光
    let keep = 1.0 - dark * u.shade.w;
    return vec4f(add + page.rgb * a * keep, 1.0 - keep * (1.0 - a));
}

@fragment
fn shade(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let at = upright(spot.xy);
    let local = middle(at);
    return outside(at, local, shape(local));
}

@fragment
fn fs(@builtin(position) spot: vec4f) -> @location(0) vec4f {
    let at = upright(spot.xy);
    let unit = u.base.w;
    let s = u.optic.x;
    let local = middle(at);
    let d = shape(local);
    let cover = clamp(0.5 - d, 0.0, 1.0);

    // 圆角外面的一点，和边上盖了一半的一圈，影子在这里一起算
    var under = textureLoad(scene, vec2i(at), 0);
    if (cover < 1.0) {
        let o = outside(at, local, max(d, 0.0));
        under = o + under * (1.0 - o.a);
    }
    if (cover <= 0.0) {
        return under;
    }

    // 从边往里多深；往外的方向；斜面多高、多陡
    let deep = max(-d, 0.0);
    let half = u.place.zw * 0.5;
    let e = 1.25 * s;
    let beside = vec2f(shape(local + vec2f(e, 0.0)), shape(local + vec2f(0.0, e)));
    let n = normalize(beside - d + vec2f(1e-6));
    let h = raised(d);
    let steep = (vec2f(raised(beside.x), raised(beside.y)) - h) * (42.0 / 1.25);
    let edge = 1.0 - smoothstep(0.0, u.optic.z, deep);

    // 中间放大一点，边上往里弯，三种颜色弯得差一点点
    let from_ = at - local + local / (1.0 + u.bend.z * h);
    let way = -n * u.optic.w * pow(edge, u.bend.x);
    var seen = vec4f(0.0);
    if (u.frost.x > 0.0) {
        let c = soft_at(from_ + way);
        seen = vec4f(whole(c), c.a);
    }
    if (u.frost.x < 1.0) {
        let c = sharp_at(from_ + way);
        var sharp = vec4f(whole(c), c.a);
        let apart = u.bend.y * dot(way, way);
        if (apart > 0.0) {
            sharp.r = whole(sharp_at(from_ + way * (1.0 + u.bend.y))).r;
            sharp.b = whole(sharp_at(from_ + way * (1.0 - u.bend.y))).b;
        }
        seen = mix(sharp, seen, u.frost.x);
    }

    let done = dyed(seen.rgb, edge * u.bend.w);
    var c = done.rgb;

    let up = clamp(-n.y, 0.0, 1.0);
    let down = clamp(n.y, 0.0, 1.0);
    let left = clamp(-n.x, 0.0, 1.0);
    let right = clamp(n.x, 0.0, 1.0);
    let bevel = u.optic.y;
    let rim = max(1.1, s);
    let brink = 1.0 - smoothstep(0.0, rim * 1.6, abs(d + rim * 1.8));

    if (u.light.x > 0.0) {
        // 上面的反光，微微发蓝
        let place = local / half;
        let top = (1.0 - smoothstep(-0.05, 0.75, place.y)) * (1.0 - place.x * 0.12) * u.light.z * 0.6 + u.light.z * 0.067;
        c *= vec3f(dim(1.0 - top), dim(1.0 - top), dim(1.0 - 0.72 * top));

        // 里面的暗：紧挨着边一圈、左边宽宽的一片、再往里一圈
        let near = smoothstep(bevel * -0.19, bevel * -0.024, d);
        c *= dim(1.0 - near * (up + left * 0.6 + right * 0.3 + down * 0.15) * u.light.y * 2.2);
        c *= dim(1.0 - smoothstep(bevel * -0.73, bevel * -0.13, d) * left * u.light.y * 2.0);
        let ring = (d + bevel * 0.45) / (bevel * 0.26);
        c *= dim(1.0 - exp(-ring * ring) * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3) * u.light.y * 1.5);
    }

    // 周围的颜色映在边上：越靠边看得越远，往里就看近处的
    let reach = u.frost.w;
    let inward = clamp(deep / (min(half.x, half.y) * 0.58), 0.0, 1.0);
    var bounce = vec3f(1.0);
    if (u.frost.z > 0.0 && inward < 1.0) {
        let look = reach * (1.0 - inward);
        let brim = at - n * d;
        let deepest = min(half.x, half.y);
        var around_ = vec3f(0.0);
        var below = vec3f(0.0);
        for (var i = 0; i < 3; i++) {
            let ahead = look * (0.4 + 0.3 * f32(i));
            let much = 0.25 + 0.1 * f32(i) - 0.05 * f32(i / 2);
            around_ += whole(soft_at(brim + n * ahead)) * much;
            below += whole(soft_at(brim - n * min(ahead, deepest))) * much;
        }
        let peak = max(max(around_.r, around_.g), around_.b);
        bounce = mix(vec3f(1.0), around_ / max(peak, 1e-3), smoothstep(0.08, 0.5, peak));
        let differs = (around_ - below) * 1.8;
        let much = max(max(abs(differs.r), abs(differs.g)), abs(differs.b));
        let hue = differs / max(much, 1e-4);
        let band = (1.0 - inward) * 0.7 * smoothstep(0.0, rim * 1.8, deep);
        let mirror = min(max(brink, band), 1.0) * min(much, 1.0) * u.frost.z;
        c *= 1.0 - max(-hue, vec3f(0.0)) * mirror * 0.65;
        c += max(clamp(below + hue, vec3f(0.0), vec3f(1.0)) - c, vec3f(0.0)) * mirror;
    }

    if (u.light.x > 0.0) {
        // 边上的一条光：右边最亮，左边次之，底下一点；远的一侧带着周围的颜色
        let along = exp(-(local.y * local.y) / (900.0 * s * s));
        let studio = right * right * along * 0.9 + down * down * 0.2 + left * left * 0.55;
        let flat_ = 1.0 / sqrt(1.0 + dot(steep, steep));
        let fresnel = pow(clamp(1.0 - flat_, 0.0, 1.0), 6.0) * right * 0.02;
        var shine = mix(vec3f(1.0), bounce, down * 0.6);
        shine = mix(shine, bounce * 0.6, left * 0.85);
        c += shine * (brink * studio * u.light.x + fresnel);
    }

    c = pressed(c, at);

    // 底边里面聚起来的一点暖光
    c += vec3f(1.0, 0.92, 0.86) * smoothstep(0.72, 0.98, 1.0 - h) * down * u.light.w;
    c = clamp(c, vec3f(0.0), vec3f(1.0));

    if (u.frame.x > 0.0 && deep < 18.0 * unit) {
        // 板子的光从正上方来：边上一条，往里一片，两侧微微暗下去
        let px = 1.0 / unit;
        let far = deep / unit;
        let bump = select(1.0 - smoothstep(7.0, 18.0, far), smoothstep(0.0, 7.0, far), far < 7.0);
        let flank = 1.0 - abs(n.y);
        c *= 1.0 - 0.019 * (up * bump + flank * (1.0 - smoothstep(5.0, 17.0, far)));
        let shine = abs(n.y * n.y * n.y);
        c += (1.0 - c) * u.frame.y * shine * max(1.0 - far / 6.0, 0.0);
        c += u.frame.x * shine * line(-d / unit, 1.02, px) / max(within(d / unit, px), 1e-4);
        // 旁边比底下鲜亮的颜色，溅到边上来
        if (u.frame.w > 0.0 && far < 12.0) {
            let wash = 1.0 - far / 12.0;
            let brim = at - n * d;
            let ray = n * 24.0 * unit;
            let near = 0.4 * whole(soft_at(brim + ray * 0.33)) + 0.35 * whole(soft_at(brim + ray * 0.66)) + 0.25 * whole(soft_at(brim + ray));
            let more = max(near - whole(soft_at(brim)), vec3f(0.0));
            let peak = max(max(more.r, more.g), more.b);
            let hue = max(max(near.r, near.g), near.b) - min(min(near.r, near.g), near.b);
            let thread = line(-d / unit, 1.2, px) / max(within(d / unit, px), 1e-4);
            c += (1.0 - c) * more * inverseSqrt(0.05 + peak) * smoothstep(0.008, 0.075, hue) * u.frame.w * (0.3 * wash * wash + 0.76 * thread);
        }
        c = min(c, vec3f(1.0));
    }

    return mix(under, laid(c, (1.0 - seen.a) * done.a), cover * u.shade.w);
}
