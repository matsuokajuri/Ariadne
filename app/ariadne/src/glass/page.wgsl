// 玻璃读的“身后的画面”：从窗口里取下来，再一级级缩小一半（和 WebGL 的 generateMipmap 一样取四点平均）。
// 还有把已经画好的一块变模糊的（CSS 的 blur）：面板刚打开时里面的字是糊的。

struct Told {
    // 取：那一层有多高（上下颠倒）；糊：中心和半宽、半高，像素
    box: vec4<f32>,
    // 糊：标准差、圆角、多显、那一层有多高（不颠倒是 0）
    more: vec4<f32>,
    // 影子往下挪多少
    down: vec4<f32>,
    // 映进来的旁边几块玻璃：左上右下，和圆角
    near: array<vec4<f32>, 8>,
    round: array<vec4<f32>, 2>,
}

@group(0) @binding(0) var<uniform> g: Told;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var from_: texture_2d<f32>;
// 画好了玻璃的画面，只有玻璃那几块是有的
@group(0) @binding(3) var after: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let a = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4(a[i], 0.0, 1.0);
}

@fragment
fn half_(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy) * 2;
    return (textureLoad(from_, p, 0) + textureLoad(from_, p + vec2(1, 0), 0)
        + textureLoad(from_, p + vec2(0, 1), 0) + textureLoad(from_, p + vec2(1, 1), 0)) * 0.25;
}

// 一格四周的画面缩小一半：长宽是单数时和 WebGL 的 generateMipmap 一样往下取整，按比例对过去读。
// box 是写到哪儿，more 是从上一级的哪儿读，都是左上角和大小。
@fragment
fn shrunk(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = (at.xy - g.box.xy) / g.box.zw * g.more.zw;
    let q = g.more.xy + clamp(p, vec2(0.5), g.more.zw - 0.5);
    return textureSampleLevel(from_, smooth_, q / vec2<f32>(textureDimensions(from_)), 0.0);
}

// 高斯的边：远在里面是 1，远在外面是 0。
fn edge(x: f32) -> f32 {
    let a = abs(x) * 0.70710678;
    let t = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    let t2 = t * t;
    return 0.5 * (1.0 + sign(x) * (1.0 - 1.0 / (t2 * t2)));
}

fn rounded(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn seen(p: vec2<f32>) -> vec4<f32> {
    // 窗口外面什么也没有，和原版一样空着，用的时候当作底色。
    if any(p < vec2(0.0)) || any(p >= g.down.xy) { return vec4(0.0); }
    let size = vec2<f32>(textureDimensions(from_));
    for (var i = 0; i < 8; i++) {
        let b = g.near[i];
        if b.z <= b.x { break; }
        if rounded(p - (b.xy + b.zw) * 0.5, (b.zw - b.xy) * 0.5, g.round[i / 4][i % 4]) < 0.0 {
            return textureSampleLevel(after, smooth_, p / size, 0.0);
        }
    }
    return textureSampleLevel(from_, smooth_, p / size, 0.0);
}

// 玻璃的边映出来的四周（engine.ts 的 AROUND_SCALE）：两个界面像素一个点，连旁边的玻璃一起。
// box 是这一块在图里的左上角和大小，more 是它从窗口的哪儿开始、一个点是几个像素。
@fragment
fn mirrored(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let t = clamp(place.xy - g.box.xy, vec2(0.5), g.box.zw - 0.5);
    let at = g.more.xy + t * g.more.z;
    let o = g.more.z * 0.25;
    return (seen(at + vec2(-o, -o)) + seen(at + vec2(o, -o)) + seen(at + vec2(-o, o)) + seen(at + vec2(o, o))) * 0.25;
}

// 一块圆角的纯色：box 是中心和半宽、半高，more.y 是圆角，more.w 是那一层有多高，颜色在 down。
@fragment
fn laid(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2(place.x, select(place.y, g.more.w - place.y, g.more.w > 0.0));
    let cover = clamp(0.5 - rounded(at.xy - g.box.xy, g.box.zw, g.more.y), 0.0, 1.0) * g.down.w;
    return vec4(g.down.rgb * cover, cover);
}

// 垫在字底下的纯色：from_ 是还没写字的时候，after 是写了字的，near[0].xy 是这两张图从窗口的哪儿开始。
// 字占了多少，从两张图的差别推出来（字不是近白就是近黑）；字不染色，底下的染。
@fragment
fn inlaid(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let u = clamp(0.5 - rounded(place.xy - g.box.xy, g.box.zw, g.more.y), 0.0, 1.0) * g.down.w;
    let at = vec2<i32>(place.xy - g.near[0].xy);
    if u <= 0.0 || any(at < vec2(0)) || any(at >= vec2<i32>(textureDimensions(from_))) { return vec4(0.0); }
    let bare = textureLoad(from_, at, 0).rgb;
    let now = textureLoad(after, at, 0).rgb;
    let d = now - bare;
    let share = select(-d / max(bare - 0.09, vec3(0.05)), d / max(1.0 - bare, vec3(0.05)), d > vec3(0.0));
    let ink = clamp(max(share.r, max(share.g, share.b)), 0.0, 1.0);
    return vec4(now + (1.0 - ink) * u * (g.down.rgb - bare), 1.0);
}

// 整块一起淡（CSS 里容器的 opacity）：from_ 是整块画完以后的样子，after 是画它以前的；
// more.x 是还剩几分以前的，down.xy 是这两张图从窗口的哪儿开始。
@fragment
fn faded(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2<i32>(place.xy - g.down.xy);
    return mix(textureLoad(from_, at, 0), textureLoad(after, at, 0), g.more.x);
}

// CSS 的 box-shadow：只在框的外面。more 是标准差、圆角、多深、那一层有多高；box.xy 往下挪多少在 down。
@fragment
fn thrown(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2(place.x, select(place.y, g.more.w - place.y, g.more.w > 0.0));
    let r = min(g.more.y, min(g.box.z, g.box.w));
    let p = at - g.box.xy;
    let outside = clamp(0.5 + rounded(p, g.box.zw, r), 0.0, 1.0);
    if outside <= 0.0 { return vec4(0.0); }
    let sigma = g.more.x;
    let q = p - vec2(0.0, g.down.x);
    // 一条条横着算，竖着加起来。
    let from_ = max(q.y - g.box.w, -3.0 * sigma);
    let to = min(q.y + g.box.w, 3.0 * sigma);
    if to <= from_ { return vec4(0.0); }
    var sum = 0.0;
    let step_ = (to - from_) / 12.0;
    for (var i = 0; i < 12; i++) {
        let y = from_ + (f32(i) + 0.5) * step_;
        let d = min(g.box.w - r - abs(q.y - y), 0.0);
        let half = g.box.z - r + sqrt(max(r * r - d * d, 0.0));
        sum += (edge((q.x + half) / sigma) - edge((q.x - half) / sigma)) * exp(-0.5 * y * y / (sigma * sigma)) * step_;
    }
    return vec4(0.0, 0.0, 0.0, sum / (sigma * 2.50662827) * g.more.z * outside);
}

// CSS 的 blur：只糊后来画上去的。画它们以前先记下那一块（after），现在的减去那时的，就是画上去的；
// 糊了再加回去，底下的玻璃不跟着糊。
// 从窗口里取一块：box.x 是那一层有多高，box.yz 是从哪儿开始。
@fragment
fn taken(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy) + vec2<i32>(g.box.yz);
    return textureLoad(from_, vec2(p.x, i32(g.box.x) - 1 - p.y), 0);
}

@fragment
fn added(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    return textureLoad(from_, p, 0) - textureLoad(after, p, 0);
}

// from_ 是画上去的那些。box 是只露出哪一块：中心和半宽、半高；more 是标准差、圆角、那一层有多高在 w；
// down.xy 是从窗口的哪儿开始。
@fragment
fn soft(@builtin(position) place: vec4<f32>) -> @location(0) vec4<f32> {
    let at = vec2(place.x, select(place.y, g.more.w - place.y, g.more.w > 0.0));
    let here = at - g.down.xy;
    let under = textureLoad(after, vec2<i32>(here), 0);
    let r = min(g.more.y, min(g.box.z, g.box.w));
    let cover = clamp(0.5 - rounded(at - g.box.xy, g.box.zw, r), 0.0, 1.0);
    if cover <= 0.0 { return under; }
    let size = vec2<f32>(textureDimensions(from_));
    let sigma = g.more.x;
    let lod = max(log2(sigma * 0.8) - 0.5, 0.0);
    var sum = vec4(0.0);
    var total = 0.0;
    for (var i = 0; i < 32; i++) {
        let f = f32(i) + 0.5;
        let far = sqrt(f / 32.0) * 2.5 * sigma;
        let a = f * 2.39996323;
        let w = exp(-0.5 * far * far / (sigma * sigma));
        let p = here + far * vec2(cos(a), sin(a));
        if all(p >= vec2(0.0)) && all(p < size) {
            sum += textureSampleLevel(from_, smooth_, p / size, lod) * w;
        }
        total += w;
    }
    return clamp(under + sum / total * cover, vec4(0.0), vec4(1.0));
}
