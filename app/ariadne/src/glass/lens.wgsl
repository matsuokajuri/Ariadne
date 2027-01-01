// liquid-glass 的着色器（engine.ts 里的 FRAGMENT），从 GLSL 逐行翻成 WGSL。
// https://github.com/bilalgursen/liquid-glass 提交 64e81488，MIT，见 licenses/liquid-glass.txt。
//
// 名字、顺序、数值都照原样，一个不改；原版写明不要“简化”它。和原版不同的只有写法：
//   · 原版用 #ifdef 拼出好几个程序，这里用 override 常量，建管线时定，画出来的一样；
//   · 原版的画面上下颠倒（WebGL），这里不颠倒；
//   · 原版每块玻璃有一张自己的“身后的画面”，这里都读整个窗口的那一张，由 uPage、uPageAround 换算位置；
//   · 原版画在自己的画布上，由网页放大、淡出、裁掉；这里直接画在窗口上，由 uGrow 换算；
//   · uKept（把不变的磨砂存下来下一帧再用）没有搬：它只省时间，不改变画面。
// 核对的办法：同一组参数在两边各画一遍，逐个像素比。

override DROPS: bool = true;
override BLOB: bool = true;
override NEAR: bool = true;
override BEND: bool = true;
override FACE: bool = true;
override TAB: bool = true;
override FRAME: bool = true;
override PASS: bool = true;
override LIT: bool = true;

struct Lens {
    uCorners: vec4<f32>, uFieldCorners: vec4<f32>,
    uDrops: array<vec4<f32>, 4>,
    uBlob: vec4<f32>, uBlobLine: vec4<f32>, uOutline: vec4<f32>, uBezel: vec4<f32>,
    uTab: vec4<f32>, uFace: vec4<f32>, uFaceBend: vec4<f32>, uFaceLight: vec4<f32>, uFaceCast: vec4<f32>,
    uFaceTint: vec4<f32>, uFrame: vec4<f32>, uGlow: vec4<f32>, uLight: vec4<f32>,
    uBlobMat: vec4<f32>, uBlobLook: vec4<f32>, uFrostPass: vec4<f32>, uAroundBox: vec4<f32>,
    uMirror: vec4<f32>, uSeen: vec4<f32>,
    uNear: array<vec4<f32>, 4>, uNearShape: array<vec4<f32>, 4>, uNearTint: array<vec4<f32>, 4>,
    uNearLine: array<vec4<f32>, 4>, uNearLook: array<vec4<f32>, 4>, uNearShade: array<vec4<f32>, 4>,
    uNearMirror: array<vec4<f32>, 4>, uNearGlow: array<vec4<f32>, 4>, uNearLight: array<vec4<f32>, 4>,
    uNearPair: array<vec4<f32>, 4>,
    // 从玻璃自己的画布换到读的那张图：左上角和大小（都是那张图的几分之几）。原版没有，等于 (0, 0, 1, 1)。
    uPage: vec4<f32>, uPageAround: vec4<f32>,
    // 四周的画面另外取了的话，它在那张图里的左上角和大小，点；没有另外取是 0。
    uAroundTile: vec4<f32>,
    // 画布放大了几倍、多显、画在上下颠倒的层里时那一层有多高（不颠倒是 0）。
    uGrow: vec4<f32>,
    uDrop: vec3<f32>, uDropCount: f32,
    uSurface: vec3<f32>, uRim: f32,
    uColor: vec3<f32>, uCaustic: f32,
    uBorder: vec3<f32>, uInner: f32,
    uFaceMore: vec3<f32>, uFaceAim: f32,
    uSize: vec2<f32>, uCenter: vec2<f32>,
    uHalf: vec2<f32>, uLightDir: vec2<f32>,
    uRoom: vec2<f32>, uAt: vec2<f32>,
    uBlobShape: vec2<f32>, uBlobNeck: vec2<f32>,
    uBlobFade: vec2<f32>, uRadial: vec2<f32>,
    uFaceMade: vec2<f32>, uFrameOn: vec2<f32>,
    uGlowHalo: vec2<f32>, uBounce: vec2<f32>,
    uUnder: vec2<f32>, uUnit: f32, uDevicePx: f32,
    uRadius: f32, uBevel: f32, uBodyX: f32, uBand: f32,
    uFieldRadius: f32, uTopRefl: f32, uTopBase: f32, uRimWidth: f32,
    uFresnel: f32, uShadow: f32, uShadowSoft: f32, uShadowOffset: f32,
    uShadowFlush: f32, uLightMix: f32, uEdgeClear: f32, uBorderWidth: f32,
    uBorderAlpha: f32, uOutlineWidth: f32, uTextured: f32, uRefract: f32,
    uMag: f32, uDisp: f32, uBlurCenter: f32, uBlurEdge: f32,
    uBlurShift: f32, uFrost: f32, uFrostBlur: f32, uFrostMix: f32,
    uFrostEdge: f32, uSaturation: f32, uBendCurve: f32, uEdgeBand: f32,
    uBezelShine: f32, uGlowBlob: f32, uBackSkip: f32, uCssPx: f32,
    uAroundScale: f32, uReach: f32, uFall: f32, uSoft: f32,
    uNearCount: f32, uNearFade: f32, uNever: f32, uPad: f32,
}

@group(0) @binding(0) var<uniform> g: Lens;
@group(0) @binding(1) var smooth_: sampler;
@group(0) @binding(2) var uBack: texture_2d<f32>;
@group(0) @binding(3) var uFront: texture_2d<f32>;
@group(0) @binding(4) var uAround: texture_2d<f32>;
@group(0) @binding(5) var uFrostPic: texture_2d<f32>;

struct Spot {
    @builtin(position) place: vec4<f32>,
    // 画布在画面上从哪一点开始（draw.rs 的 `pass`）：它左边、上边多画的那一列、一行不显示。
    @location(0) @interpolate(flat) from_: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32, @builtin(instance_index) from_: u32) -> Spot {
    let a = array(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return Spot(vec4(a[i], 0.0, 1.0), vec2(f32(from_ & 0xffffu), f32(from_ >> 16u)));
}

// GLSL 的 smoothstep：两头颠倒也照公式算（WGSL 的不保证）。
fn ease(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp((x - a) / (b - a), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}
fn most3(c: vec3<f32>) -> f32 { return max(max(c.r, c.g), c.b); }
fn least3(c: vec3<f32>) -> f32 { return min(min(c.r, c.g), c.b); }

// design units -> texture uv
fn toUv(d: vec2<f32>) -> vec2<f32> {
    let q = d * g.uUnit;
    return clamp(vec2(q.x / g.uSize.x, q.y / g.uSize.y), vec2(0.0005), vec2(0.9995));
}
fn backdrop(st: vec2<f32>, lod: f32) -> vec3<f32> {
    let c = textureSampleLevel(uBack, smooth_, g.uPage.xy + st * g.uPage.zw, max(lod - g.uBackSkip, 0.0));
    return c.rgb + (1.0 - c.a) * g.uSurface;
}
// One level of its own picture of the surroundings: each level is half the last, rounded down, as
// WebGL makes them for a texture of its own.
fn aroundAt(st: vec2<f32>, level: f32) -> vec4<f32> {
    let i = min(level, f32(textureNumLevels(uAround)) - 1.0);
    let k = exp2(i);
    let size = max(floor(g.uAroundTile.zw / k), vec2(1.0));
    let at = floor(g.uAroundTile.xy / k) + clamp(st * size, vec2(0.5), size - 0.5);
    return textureSampleLevel(uAround, smooth_, at / vec2<f32>(textureDimensions(uAround, i32(i))), i);
}
// What surrounds the glass (GlassLens.reflection), at a point of the canvas in design units and
// blurred over spread. Where the picture is empty, or there is none, it is the surface colour.
fn around(d: vec2<f32>, spread: f32) -> vec3<f32> {
    let st = clamp((d - g.uAroundBox.xy) / g.uAroundBox.zw, vec2(0.002), vec2(0.998));
    let lod = log2(max(spread * g.uAroundScale, 1.0));
    var c: vec4<f32>;
    if g.uAroundTile.z > 0.0 {
        let least = floor(lod);
        c = mix(aroundAt(st, least), aroundAt(st, least + 1.0), lod - least);
    } else {
        c = textureSampleLevel(uAround, smooth_, g.uPageAround.xy + st * g.uPageAround.zw, lod);
    }
    return c.rgb + (1.0 - c.a) * g.uSurface;
}

// The lifted lens of a tab bar (GlassTabBar): the optics of github.com/unzoid/liquid-glass (MIT).
fn tabProfile(within: f32, band: f32) -> f32 {
    let t = clamp(within / max(band, 1e-4), 0.0, 1.0);
    return 1.0 - sqrt(t * (2.0 - t));
}
fn faceCover(d: f32, px: f32) -> f32 {
    return 1.0 - ease(-0.8 * px, 0.8 * px, d);
}
// A thin line that fades out from the edge towards positive d.
fn faceLine(d: f32, width: f32, px: f32) -> f32 {
    let line = 7.0 * (faceCover(d - width * 0.173, px) + faceCover(d - width * 0.827, px)) + 16.0 * faceCover(d - width * 0.5, px);
    return max(line / 30.0 - faceCover(d, px), 0.0);
}
// A gaussian edge: 0 far below x, 1 far above it.
fn faceEdge(x: f32) -> f32 {
    let a = abs(x) * 0.70710678;
    let t = 1.0 + a * (0.278393 + a * (0.230389 + a * (0.000972 + a * 0.078108)));
    let t2 = t * t;
    return 0.5 * (1.0 + sign(x) * (1.0 - 1.0 / (t2 * t2)));
}
fn faceLuma(c: vec3<f32>) -> f32 { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
// The light on a frosted face, from straight above: a faint shade inside the lit edge and along
// the flanks, a sheen just inside the top and the bottom, and a thin line of light on the rim.
fn faceFinish(seen_: vec3<f32>, n: vec2<f32>, d: f32, px: f32, light: vec2<f32>, follow: f32) -> vec3<f32> {
    var seen = seen_;
    // (Below 0: the kit's own light is laid on it instead, in main.)
    if d <= -18.0 || follow < 0.0 { return seen; }
    let depth = max(-d, 0.0);
    // (follow: how much of it comes from the pointer's side, on the glass that asks for it.)
    let from_ = normalize(mix(vec2(0.0, -1.0), g.uLightDir, follow) + vec2(1e-4, 0.0));
    let facing = select(-n.y, dot(n, from_), follow > 0.0);
    let flank = 1.0 - abs(facing);
    let bump = select(1.0 - ease(7.0, 18.0, depth), ease(0.0, 7.0, depth), depth < 7.0);
    seen *= 1.0 - 0.019 * (max(facing, 0.0) * bump + flank * (1.0 - ease(5.0, 17.0, depth)));
    var shine = abs(facing * facing * facing);
    // The side the pointer is on is the lit one, the far side only answers it.
    shine *= mix(1.0, select(0.6, 2.8, facing > 0.0), follow);
    seen += (1.0 - seen) * light.y * shine * max(1.0 - depth / 6.0, 0.0);
    return min(seen + light.x * shine * faceLine(-d, 1.02, px) / max(faceCover(d, px), 1e-4), vec3(1.0));
}
// The dark line just outside the rim, over what lies there: darkest on the flanks.
fn faceHairline(page: vec3<f32>, n: vec2<f32>, d: f32, px: f32, dark: vec2<f32>) -> f32 {
    return faceLine(d, 0.85, px) * min(dark.x * mix(dark.y, 1.0, 1.0 - abs(n.y)) / max(faceLuma(page), 0.35), 0.9);
}
// A capsule: the way out at a point, and how far out it is.
fn tabField(p: vec2<f32>, h: vec2<f32>) -> vec3<f32> {
    let r = min(h.x, h.y);
    let v = p - clamp(p, r - h, h - r);
    let l = length(v);
    return vec3(select(vec2(0.0, -1.0), v / l, l > 1e-4), l - r);
}
fn tabUv(p: vec2<f32>) -> vec2<f32> {
    return toUv(g.uCenter + vec2(g.uBodyX, 0.0) + p * g.uCssPx * g.uFaceCast.w);
}
fn tabSeen(p: vec2<f32>, h: vec2<f32>) -> vec3<f32> {
    let f = tabField(p, h);
    if f.z >= 0.0 { return backdrop(tabUv(p), 0.0); }
    let within = -f.z;
    let size = 2.0 * min(h.x, h.y);
    let inner = min(60.0, 0.15 * size) * g.uTab.x * tabProfile(within, min(0.1 * size, 20.0) * g.uTab.x);
    let below = 9.0 * g.uTab.y * tabProfile(within + inner, 36.0);
    let ground = backdrop(tabUv(p + f.xy * (below * g.uTab.x - inner)), 0.0);
    let material = 0.2 * size * g.uTab.x * tabProfile(within, 0.16 * size);
    let content = 17.5 * g.uTab.x * tabProfile(within + material, 11.2);
    var label = textureSampleLevel(uFront, smooth_, tabUv((p - f.xy * (material + content)) / max(g.uTab.z, 1e-3)), 0.0);
    // (On dark glass the ink takes some of the light behind it.)
    label = vec4(min(label.rgb + label.a * g.uTab.w * 0.62 * max(ground - 0.06, vec3(0.0)), vec3(label.a)), label.a);
    return label.rgb + ground * (1.0 - label.a);
}
// What the lens shows at a point. (Its light, rim and shadow are the kit's own, or tabFace's.)
fn tabLens(p: vec2<f32>) -> vec3<f32> {
    let h = g.uHalf / (g.uCssPx * g.uFaceCast.w);
    let px = g.uDevicePx / (g.uCssPx * g.uFaceCast.w);
    let f = tabField(p, h);
    let n = f.xy;
    let depth = max(-f.z, 0.0);
    var seen = tabSeen(p, h);
    // The colours part along the rim: seven images, each in its share of the spectrum.
    if depth < 14.0 {
        let way = mat2x2<f32>(-0.258819, 0.965926, 0.965926, 0.258819) * n * (2.0 * min(h.x, h.y) * g.uTab.x / 57.0);
        let w1 = tabSeen(p + way, h);
        let c1 = tabSeen(p - way, h);
        let w2 = tabSeen(p + 2.0 * way, h);
        let c2 = tabSeen(p - 2.0 * way, h);
        let w3 = tabSeen(p + 3.0 * way, h);
        let c3 = tabSeen(p - 3.0 * way, h);
        let parted = vec3(
            (w1.r + 2.0 * w2.r + 3.0 * w3.r) / 6.0,
            (3.0 * seen.g + 2.0 * (w1.g + c1.g) + w2.g + c2.g) / 9.0,
            (c1.b + 2.0 * c2.b + 3.0 * c3.b) / 6.0);
        seen = mix(seen, parted, (1.0 - depth / 14.0) * ease(0.0, px, depth) * g.uTab.x);
    }
    return seen;
}
// The lens over a bar with a frosted face: its light goes with the bar's. Outside it, a soft ring
// of shadow just past its lower edge, and a hairline round it.
fn tabFace(p: vec2<f32>) -> vec4<f32> {
    let h = g.uHalf / g.uCssPx;
    let px = g.uDevicePx / g.uCssPx;
    let f = tabField(p, h);
    let n = f.xy;
    let d = f.z;
    let cover = faceCover(d, px);
    var dark = 0.0;
    if cover < 1.0 {
        let sigma = mix(1.0, 3.0, g.uTab.x);
        let drop = tabField(p - vec2(0.0, 8.0), h).z;
        dark = 0.1 * g.uTab.x * (faceEdge((drop + 4.0) / sigma) - faceEdge(drop / sigma));
        dark += min((1.45 + 0.6 * abs(n.y)) * faceHairline(backdrop(toUv(g.uCenter + vec2(g.uBodyX, 0.0) + p * g.uCssPx), 0.0), n, d, px, g.uFaceLight.zw), 0.95) * g.uTab.x * (1.0 - dark);
    }
    if cover <= 0.0 { return vec4(0.0, 0.0, 0.0, dark); }
    var seen = tabLens(p / g.uFaceCast.w);
    let depth = max(-d, 0.0);
    let weight = g.uTab.x * (1.0 - ease(0.16, 0.4, depth / min(h.x, h.y)));
    if weight > 0.0 {
        var lit = faceFinish(seen, n, d, px, g.uFaceLight.xy, g.uFaceAim);
        lit *= 1.0 - min(faceLine(-d, px * 0.9, px) / max(cover, 1e-4), 1.0) * mix(0.16, 0.07 * (1.0 - abs(n.y)), g.uTab.w);
        seen = mix(seen, lit, weight);
    }
    return vec4(seen * cover, cover + dark * (1.0 - cover));
}
// Frosted glass: the backdrop under a gaussian blur of deviation sigma (design units),
// gathered from 32 taps on a golden-angle spiral out to 2.5 deviations. Each tap reads a
// mip about as wide as the gap between taps, so the frost stays smooth while the backdrop moves.
fn frosted(p: vec2<f32>, sigma: f32) -> vec3<f32> {
    let lod = max(log2(sigma * 0.8 * g.uUnit) - 0.5, 0.0);
    var sum = vec3(0.0);
    var total = 0.0;
    for (var i = 0; i < 32; i++) {
        let f = f32(i) + 0.5;
        let r = sqrt(f / 32.0) * 2.5 * sigma;
        let a = f * 2.39996323;
        let w = exp(-0.5 * r * r / (sigma * sigma));
        sum += backdrop(toUv(p + r * vec2(cos(a), sin(a))), lod) * w;
        total += w;
    }
    return sum / total;
}
// The sharp bend: the backdrop at p pushed by bend, its colours split slightly.
fn bent(p: vec2<f32>, bend: vec2<f32>, split: f32, lod: f32) -> vec3<f32> {
    return vec3(
        backdrop(toUv(p + bend * (1.0 + split)), lod).r,
        backdrop(toUv(p + bend), lod).g,
        backdrop(toUv(p + bend * (1.0 - split)), lod).b);
}
fn roundRect(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + r;
    return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
}
// Corners that ease into the edges: a squircle at smoothing 0.8125, that of
// github.com/unzoid/liquid-glass (corners.glsl, MIT), its fit as it stands. psi: the angle
// round the arc's centre from the edge's own axis. Returns rho / r and its slope.
fn squircleTurn(s: f32, psi: f32) -> vec2<f32> {
    let from_ = 1.5707963 - 0.7853982 * s;
    if s < 1e-3 || psi <= from_ { return vec2(1.0, 0.0); }
    let span = 1.5707963 + atan(s) - from_;
    let root = sqrt(1.0 + s * s);
    let m1 = s * root * span;
    let k1 = s * s * (-0.76417 + s * (0.00658 + s * (1.63745 - 0.77474 * s)));
    let k2 = s * s * (0.29963 + s * (-0.15395 + s * (0.60184 + 0.57503 * s)));
    let u = clamp((psi - from_) / span, 0.0, 1.0);
    let v = 1.0 - u;
    let bump = u * u * v * v;
    let bumps = 2.0 * u * v * v - 2.0 * u * u * v;
    let at = 1.0 + u * u * ((3.0 - 2.0 * u) * (root - 1.0) + (u - 1.0) * m1) + k1 * bump + k2 * bump * u;
    let slope = u * (6.0 * v * (root - 1.0) + (3.0 * u - 2.0) * m1) + k1 * bumps + k2 * (bumps * u + bump);
    return vec2(at, slope / span);
}
fn squircle(p: vec2<f32>, b: vec2<f32>, r_: f32, much: f32) -> f32 {
    let r = min(r_, min(b.x, b.y));
    let q = abs(p) - b + r;
    let edge = max(q.x, q.y) - r;
    if r < 1e-3 { return edge; }
    let s = clamp(b / r - 1.0, vec2(0.0), vec2(0.8125 * much));
    let span = length(q);
    // The corner lies between the rays (1, -s.y) and (-s.x, 1).
    if span < 1e-4 || q.y < -s.y * q.x || q.x < -s.x * q.y { return edge; }
    let phi = atan2(q.y, q.x);
    let top = phi > 0.7853982;
    let turn = squircleTurn(select(s.y, s.x, top), select(1.5707963 - phi, phi, top));
    let slope = turn.y / turn.x;
    return max((span - r * turn.x) * inverseSqrt(1.0 + slope * slope), edge);
}
// The body: a rounded box with a radius of its own in each corner.
fn bodyRect(p: vec2<f32>, r: vec4<f32>) -> f32 {
    let c = select(select(r.z, r.y, p.y < 0.0), select(r.w, r.x, p.y < 0.0), p.x < 0.0);
    if FACE && g.uFaceMade.y > 0.0 { return squircle(p, g.uHalf, c, g.uFaceMade.y); }
    return roundRect(p, g.uHalf, c);
}
fn melt(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (a - b) / k, 0.0, 1.0);
    return mix(a, b, h) - k * h * (1.0 - h);
}
// The glass shape: a pill body, smoothly unioned with a separating droplet.
fn bodyShape(p: vec2<f32>) -> f32 {
    var body = bodyRect(p - vec2(g.uBodyX, 0.0), g.uCorners);
    if DROPS {
        if g.uDrop.y > 0.0 {
            let d = length(p - vec2(g.uDrop.x, 0.0)) - g.uDrop.y;
            let k = max(g.uDrop.z, 1e-3);
            let h = clamp(0.5 + 0.5 * (d - body) / k, 0.0, 1.0);
            body = mix(d, body, h) - k * h * (1.0 - h);
        }
        // A row of droplets: each melts into the body and the droplets before it, so they leave as a chain.
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uDropCount { break; }
            body = melt(length(p - g.uDrops[i].xy) - g.uDrops[i].z, body, max(g.uDrops[i].w, 1e-3));
        }
    }
    return body;
}
fn blobRect(p: vec2<f32>) -> f32 {
    if FACE && g.uFrameOn.y > 0.0 { return squircle(p - g.uBlob.xy, g.uBlob.zw, g.uBlobShape.x, 1.0); }
    return roundRect(p - g.uBlob.xy, g.uBlob.zw, g.uBlobShape.x);
}
// ...and with the optional second box (uBlobShape.y = its bridge softness, 0 = none).
fn blobSoft(p: vec2<f32>) -> f32 {
    var k = g.uBlobShape.y;
    if g.uBlobNeck.y > 0.0 {
        let n = (p.x - g.uBlobNeck.x) / g.uBlobNeck.y;
        // A peaked falloff: as the softness drops, the bridge thins into a thread before it breaks.
        k *= exp(0.2 - sqrt(n * n + 0.04));
    }
    // On a small body the bridge belongs to the side that faces the second box: towards the far
    // edge the softness fades out (uBlobFade: how much, and how far in), or it raises a ridge there.
    if g.uBlobFade.x > 0.0 {
        let back = ease(-g.uHalf.y, -g.uHalf.y + 2.0 * g.uHalf.y * max(g.uBlobFade.y, 0.01), p.y * sign(g.uBlob.y));
        k *= mix(1.0, back, g.uBlobFade.x);
    }
    return max(k, 1e-3);
}
// The glass's own shape: the body, its droplet and its blob.
fn selfShape(p: vec2<f32>) -> f32 {
    let s = bodyShape(p);
    if !BLOB || g.uBlobShape.y <= 0.0 { return s; }
    return melt(blobRect(p), s, blobSoft(p));
}
// A glass this one melts into (COHESION): a rounded box.
fn nearBox(i: i32, p: vec2<f32>) -> f32 {
    return roundRect(p - g.uNear[i].xy, g.uNear[i].zw, g.uNearShape[i].x);
}
// The shape: its own, melted into every glass within reach.
fn shape(p: vec2<f32>) -> f32 {
    var s = selfShape(p);
    if NEAR {
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            s = melt(nearBox(i, p), s, max(g.uNearShape[i].z, 1e-3));
        }
    }
    return s;
}
// What casts the drop shadow: the body alone once a blob has a glass of its own.
fn caster(p: vec2<f32>) -> f32 {
    if g.uBlobShape.y > 0.0 && g.uBlobLine.z > 0.5 { return bodyShape(p); }
    return shape(p);
}
// The body with corners at least as round as the bend is deep (see uBand in main).
fn field(p: vec2<f32>) -> f32 {
    var f = bodyRect(p - vec2(g.uBodyX, 0.0), g.uFieldCorners);
    if BLOB && g.uBlobShape.y > 0.0 { f = melt(blobRect(p), f, blobSoft(p)); }
    if NEAR {
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            f = melt(roundRect(p - g.uNear[i].xy, g.uNear[i].zw, g.uNearShape[i].y), f, max(g.uNearShape[i].z, 1e-3));
        }
    }
    return f;
}
// The reference darkens linear colour; on sRGB values the same factor is k^(1/2.2).
fn dim(k: f32) -> f32 { return pow(clamp(k, 0.0, 1.0), 1.0 / 2.2); }
fn dim3(k: vec3<f32>) -> vec3<f32> { return pow(clamp(k, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2)); }
fn height(p: vec2<f32>, bevel: f32) -> f32 {
    let t = pow(clamp(-shape(p) / bevel, 0.0, 1.0), 1.0 / 1.4);
    return sqrt(1.0 - (1.0 - t) * (1.0 - t));
}
// Radial bend (the SVG card's): towards the centre, strongest at the rim, fading over the
// half size. uRadial is the full bend per axis (design units); uEdgeBand / 0.35 = bendDepth.
fn radialRatio(d: f32) -> f32 {
    return clamp(1.0 - abs(d) / (min(g.uHalf.x, g.uHalf.y) * g.uEdgeBand / 0.35), 0.0, 1.0);
}
// d = shape(q): the caller has it already.
fn radialBend(q: vec2<f32>, d: f32) -> vec2<f32> {
    let c = q - vec2(g.uBodyX, 0.0);
    let k = pow(radialRatio(d), g.uBendCurve) * ease(1.5 * g.uCssPx, -0.5 * g.uCssPx, d);
    return -c / max(length(c), 1e-4) * k * g.uRadial;
}
// Frost after the bend: every tap is bent on its own, and taps outside the glass are left
// out (the SVG filter saw nothing beyond the card), so the rim keeps its colour.
fn frostedRadial(q: vec2<f32>, dq: f32, sigma: f32) -> vec3<f32> {
    let lod = max(log2(sigma * 0.8 * g.uUnit) - 0.5, 0.0);
    var sum = vec3(0.0);
    var total = 0.0;
    for (var i = 0; i < 32; i++) {
        let f = f32(i) + 0.5;
        let r = sqrt(f / 32.0) * 2.5 * sigma;
        let a = f * 2.39996323;
        let t = q + r * vec2(cos(a), sin(a));
        // One shape per tap: it masks the tap and bends it.
        let dt = shape(t);
        let w = exp(-0.5 * r * r / (sigma * sigma)) * step(dt, 0.0);
        sum += backdrop(toUv(g.uCenter + t + radialBend(t, dt)), lod) * w;
        total += w;
    }
    if total > 1e-4 { return sum / total; }
    return backdrop(toUv(g.uCenter + q + radialBend(q, dq)), lod);
}
// How much of the frost this deep in the glass is read from the picture (0 = worked out here).
// Within four of the picture's texels of the rim it is worked out in full: it changes too fast
// there for a smaller picture. The picture fades in over the inner half of that band.
fn frostDeep(d: f32) -> f32 {
    if !PASS || g.uFrostPass.x < 1.5 { return 0.0; }
    let band = 4.0 * g.uFrostPass.y * g.uDevicePx;
    return 1.0 - ease(-band, -0.5 * band, d);
}
fn frostPicture(fc: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(uFrostPic, smooth_, fc * g.uFrostPass.zw, 0.0).rgb;
}
// The frost of a frosted face: as frosted, averaged as colour^gamma (uFaceBend.w).
fn faceFrost(p: vec2<f32>, sigma: f32) -> vec3<f32> {
    let lod = max(log2(sigma * 0.8 * g.uUnit) - 0.5, 0.0);
    var sum = vec3(0.0);
    var total = 0.0;
    for (var i = 0; i < 32; i++) {
        let f = f32(i) + 0.5;
        let r = sqrt(f / 32.0) * 2.5 * sigma;
        let a = f * 2.39996323;
        let w = exp(-0.5 * r * r / (sigma * sigma));
        sum += pow(max(backdrop(toUv(p + r * vec2(cos(a), sin(a))), lod), vec3(0.0)), vec3(g.uFaceBend.w)) * w;
        total += w;
    }
    return pow(sum / total, vec3(1.0 / g.uFaceBend.w));
}
// A frosted face at a point (design units) d from the rim, n the way out there. frost: what lies behind,
// already bent and blurred. The tone, the colour around it caught by the rim, and the light.
fn faceGlass(frost: vec3<f32>, local: vec2<f32>, n: vec2<f32>, d: f32) -> vec3<f32> {
    let px = g.uDevicePx / g.uCssPx;
    let dist = d / g.uCssPx;
    let within = max(-dist, 0.0);
    let halfMin = min(g.uHalf.x, g.uHalf.y) / g.uCssPx;
    let luma = faceLuma(frost);
    let most = most3(frost);
    let chroma = most - least3(frost);
    let saturation = g.uFace.w * (1.0 - 0.38 * ease(0.12, 0.72, chroma));
    // (No lift: clear glass, which has no tone of its own.)
    var seen = frost;
    if g.uFace.x > 0.0 {
        seen = clamp(vec3(g.uFace.x + luma * (g.uFace.y - g.uFace.z * luma)) + (frost - luma) * saturation, vec3(0.0), vec3(1.0));
    }
    // The outermost point sees both sides of the edge.
    if within < 1.0 && g.uFace.x > 0.0 {
        let outer = max(16.0, halfMin * 0.5) * tabProfile(within, max(16.0, halfMin * 0.4));
        seen = mix(seen, faceFrost(g.uCenter + local + n * outer * g.uCssPx, g.uFaceMore.y), 0.6 * (1.0 - within));
    }
    if g.uFaceTint.a > 0.0 { seen = mix(seen, clamp(g.uFaceTint.rgb * (0.75 + 0.5 * faceLuma(seen)), vec3(0.0), vec3(1.0)), g.uFaceTint.a); }
    var lit = faceFinish(seen, n, dist, px, g.uFaceLight.xy, g.uFaceAim);
    // Colour brighter than what is under the rim, up to 60px off, spills onto it.
    let crisp = g.uFaceMore.y <= 0.0;
    let reach = min(select(12.0, 5.0, crisp), 0.6 * halfMin);
    if within < reach && g.uFaceAim >= 0.0 {
        let wash = 1.0 - within / reach;
        let edge = g.uCenter + local - n * d;
        let ray = n * 60.0 * g.uCssPx;
        // (Read from the picture of the surroundings: the glass's own ends well before that.)
        let soft = g.uFaceMore.y * 1.6;
        var nearby: vec3<f32>;
        if crisp {
            // Sharp glass: a narrow fan of points, so that one stroke counts for little.
            let side = vec2(-ray.y, ray.x) * 0.1;
            nearby = 0.24 * around(edge + ray * 0.24 - side, 0.0) + 0.22 * around(edge + ray * 0.4 + side, 0.0) + 0.2 * around(edge + ray * 0.57, 0.0) + 0.18 * around(edge + ray * 0.76 - side, 0.0) + 0.16 * around(edge + ray * 0.98 + side, 0.0);
        } else {
            let far = around(edge + ray, soft);
            nearby = max(0.42 * around(edge + ray * 0.33, soft) + 0.34 * around(edge + ray * 0.66, soft) + 0.24 * far, 0.62 * far);
        }
        let hue = most3(nearby) - least3(nearby);
        if hue > 0.008 {
            let delta = max(nearby - around(edge, soft), vec3(0.0));
            let peak = most3(delta);
            if peak > 0.0 {
                let bevel = faceLine(-dist, 1.2, px) / max(faceCover(dist, px), 1e-4);
                let off = (local - n * d - vec2(g.uBodyX, 0.0)) / g.uHalf;
                let glint = 1.0 - ease(0.0, 0.75, abs(dot(off, vec2(-n.y, n.x))));
                lit += (1.0 - lit) * delta * select(inverseSqrt(0.05 + peak), 0.55, crisp) * ease(0.008, 0.075, hue) * (0.3 * wash * wash + (0.66 + 0.2 * glint) * bevel);
            }
        }
    }
    return lit;
}

@fragment
fn fs(spot: Spot) -> @location(0) vec4<f32> {
    let place = spot.place;
    let at = vec2(place.x, select(place.y, g.uGrow.w - place.y, g.uGrow.w > 0.0));
    let seen = drawn((at - g.uAt) / g.uGrow.xy) * g.uGrow.z;
    return select(vec4(0.0), seen, all(place.xy > spot.from_));
}

fn drawn(spot: vec2<f32>) -> vec4<f32> {
    // The frost's own pass draws one texel for every uFrostPass.y pixels each way, and a little
    // past the rim, so that a pixel on the rim finds its neighbours in the picture.
    let pre = PASS && g.uFrostPass.x > 0.5 && g.uFrostPass.x < 1.5;
    var fc = spot;
    if pre { fc *= g.uFrostPass.y; }
    let frostReach = select(1.0, 1.0 + 2.0 * g.uFrostPass.y * g.uDevicePx, pre);
    let px = fc;
    let local = px / g.uUnit - g.uCenter;
    let dist = shape(local);
    let wide_ = fwidth(dist);
    let faced = FACE && g.uFaceBend.x > 0.0;
    // Laid over the lens's own glass: that one is drawn too, and has the frost's own pass to itself.
    let blends = faced && g.uFaceMore.x < 1.0;
    if TAB && faced && g.uTab.x > 0.0 {
        if pre { return vec4(0.0); }
        return tabFace((local - vec2(g.uBodyX, 0.0)) / g.uCssPx);
    }

    // Melted into other glass (COHESION), both canvases draw one body: each its own side of the line
    // where the two glasses are as near (side: how much nearer the nearest neighbour is here). What
    // the look depends on is shared across the bridge: a neighbour takes r / (1 + Σ r) of it, none
    // deep in this glass, half on that line, all of it deep in its own glass. Both canvases work out
    // the same values on the line, so it does not show. Without neighbours, each is this glass's own.
    var side = -1.0;
    var share = 1.0;
    var mine = dist;
    var nearTotal = 1.0;
    var nearT = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    var nearD = array<f32, 4>(0.0, 0.0, 0.0, 0.0);
    var scale = 1.0;
    var bevel = g.uBevel;
    var refract_ = g.uRefract;
    var blurShift = g.uBlurShift;
    var shadowAmount = g.uShadow;
    var shadowSoft = g.uShadowSoft;
    var shadowOffset = g.uShadowOffset;
    var ny = local.y / g.uHalf.y;
    var nx = (local.x - g.uBodyX) / g.uHalf.x;
    var ly = local.y;
    var lightDir = g.uLightDir;
    var lineColor = g.uBorder;
    var lineAlpha = step(1e-4, g.uBorderWidth) * g.uBorderAlpha;
    var lineWidth = g.uBorderWidth;
    var mirrorShape = vec3(g.uMirror.z, g.uReach, g.uSoft);
    var glowNear = 0.0;
    var lightNear = 0.0;
    var ownLight = 1.0;
    if NEAR && g.uNearCount > 0.0 {
        mine = selfShape(local);
        var nearest = 1e9;
        var sumScale = 1.0;
        var sumBevel = g.uBevel;
        var sumRefract = g.uRefract;
        var sumShadow = vec3(g.uShadow, g.uShadowSoft, g.uShadowOffset);
        var sumPlace = vec3(ny, nx, ly);
        var sumDir = g.uLightDir;
        var sumLine = g.uBorder * lineAlpha;
        var sumAlpha = lineAlpha;
        var sumWidth = g.uBorderWidth * lineAlpha;
        var sumMirror = mirrorShape;
        var apartAll = 0.0;
        var glowJoined = 0.0;
        var lightJoined = 0.0;
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            let d = nearBox(i, local);
            nearD[i] = d;
            nearest = min(nearest, d);
            // How far this point has gone over to the neighbour: 0 to 1 across the bridge's softness.
            let t = clamp(0.5 + (mine - d) / max(g.uNearShape[i].z, 1e-3), 0.0, 1.0);
            nearT[i] = t;
            let r = t / max(1.0 - t, 1e-4);
            nearTotal += r;
            let n = g.uNear[i];
            sumScale += r * g.uNearShade[i].w;
            sumBevel += r * g.uNearShape[i].w;
            sumRefract += r * g.uNearLook[i].x;
            sumShadow += r * g.uNearShade[i].xyz;
            sumPlace += r * vec3((local.y - n.y) / n.w, (local.x - n.x) / n.z, local.y - n.y);
            sumDir += r * vec2(cos(g.uNearLook[i].w), sin(g.uNearLook[i].w));
            let a = g.uNearLine[i].w;
            sumLine += r * a * g.uNearLine[i].rgb;
            sumAlpha += r * a;
            sumWidth += r * a * g.uNearLook[i].z;
            sumMirror += r * g.uNearMirror[i].xyz;
            // The light of a press on either glass: shared like the rest while they are apart, and all of
            // it everywhere once they are joined, so it runs on through the whole body.
            // ...fading as it goes deeper into this glass from the line between them, as a reflection would.
            let join = g.uNearPair[i].y * exp(-max(d - mine, 0.0) / max(g.uHalf.y * g.uNearFade, 0.5));
            let apart = r * (1.0 - join);
            apartAll += apart;
            let gd = (local - g.uNearGlow[i].xy) / max(g.uNearGlow[i].z, 1.0);
            let glow = g.uNearGlow[i].w * exp(-dot(gd, gd));
            let light = g.uNearLight[i].w * max(1.0 - length(local - g.uNearLight[i].xy) / max(g.uNearLight[i].z, 1e-3), 0.0);
            glowNear += apart * glow;
            lightNear += apart * light;
            glowJoined += join * glow;
            lightJoined += join * light;
        }
        side = mine - nearest;
        share = clamp(0.5 - side / (4.0 * g.uDevicePx), 0.0, 1.0);
        // Lengths built into the look (in design units) follow the shared design unit.
        scale = sumScale / nearTotal;
        bevel = sumBevel / nearTotal;
        refract_ = sumRefract / nearTotal;
        blurShift = g.uBlurShift + log2(max(scale, 1e-3));
        shadowAmount = sumShadow.x / nearTotal;
        shadowSoft = sumShadow.y / nearTotal;
        shadowOffset = sumShadow.z / nearTotal;
        ny = sumPlace.x / nearTotal;
        nx = sumPlace.y / nearTotal;
        ly = sumPlace.z / nearTotal;
        if dot(sumDir, sumDir) > 1e-6 { lightDir = normalize(sumDir); }
        lineAlpha = sumAlpha / nearTotal;
        if sumAlpha > 1e-4 {
            lineColor = sumLine / sumAlpha;
            lineWidth = sumWidth / sumAlpha;
        }
        mirrorShape = sumMirror / nearTotal;
        glowNear = glowNear / nearTotal + glowJoined;
        lightNear = lightNear / nearTotal + lightJoined;
        ownLight = 1.0 - apartAll / nearTotal;
    }

    // How much of the glass is here (mask), and how much of it this canvas draws (cover). Past the
    // line, the neighbour's own canvas draws the body: here only this glass's share of the shadow the
    // two cast together. Along the line the two canvases cross-fade over a few px: the one beneath
    // draws its glass a little past the line, and the one above fades in over it, so what little the
    // two pictures differ by (each blurs its own picture of the page) does not show as a line.
    var aa = max(wide_, 1e-4);
    if faced && !blends { aa = 0.8 * g.uDevicePx; }
    let mask = 1.0 - ease(-aa, aa, dist);
    var cover = 1.0;
    if NEAR && g.uNearCount > 0.0 {
        let fade = 4.0 * g.uCssPx;
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            let s = mine - nearD[i];
            if g.uNearPair[i].x > 0.5 { cover *= step(s, fade + 2.0 * g.uDevicePx); }
            else { cover *= ease(fade, -fade, s); }
        }
    }
    // Where the glass covers the pixel whole, nothing of what lies outside it shows: neither the
    // shadow nor the lines beyond the edge are worked out there.
    let bare = !pre && mask * cover < 1.0;

    // Drop shadow: tight + ambient, kept near the glass, faded before the canvas edge.
    // (uRoom: what the canvas keeps at its sides and top for the glass alone. The shadow ends before it.)
    let border = min(min(px.x - g.uRoom.x, px.y - g.uRoom.y), min(g.uSize.x - px.x - g.uRoom.x, g.uSize.y - px.y));
    // One glass over the other, the upper one's shadow falls across the line between the two, onto
    // the lower one's side, and the shared place (ny) there says "above my middle: no shadow": the
    // shadow would stop at the line. So stacked glasses each cast their own shadow whole, on both
    // sides of the line, as two that have not melted do (see share below). stacked: 0 for glasses
    // side by side, where nothing of this is done, to 1 for one right over the other.
    var stacked = 0.0;
    if NEAR && bare && g.uNearCount > 0.0 {
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            let n = g.uNear[i];
            let gapX = abs(n.x - g.uBodyX) - g.uHalf.x - n.z;
            let gapY = abs(n.y) - g.uHalf.y - n.w;
            stacked = max(stacked, ease(0.0, 1.0, (gapY - gapX) / max(min(g.uHalf.y, n.w), 1e-3)));
        }
    }
    var sh = 0.0;
    var shaded = bare && (g.uShadow > 0.0 || g.uNearCount > 0.0);
    // (A face casts its own, below.)
    if faced && !blends { shaded = false; }
    if shaded {
        let vFade = ease(-0.1, 0.9, ny) * 0.92 + 0.08;
        // (uShadowFlush: the shadow is whole from the edge on, with no lighter band between it and the glass.)
        let outside = mix(ease(-4.0 * scale, 14.0 * scale, dist), 1.0, g.uShadowFlush);
        let near = 1.0 - ease(-6.0 * scale, shadowSoft, caster(local - vec2(0.0, shadowOffset)));
        let far = 1.0 - ease(-10.0 * scale, shadowSoft * 1.5, caster(local - vec2(0.0, shadowOffset * 1.6)));
        sh = clamp((near + far) * shadowAmount * vFade * outside, 0.0, 0.85) * ease(0.0, 14.0, border);
        if stacked > 0.0 {
            let alone = g.uBlobShape.y > 0.0 && g.uBlobLine.z > 0.5;
            let nearAt = local - vec2(0.0, g.uShadowOffset);
            let farAt = local - vec2(0.0, g.uShadowOffset * 1.6);
            let ownNear = 1.0 - ease(-6.0, g.uShadowSoft, select(selfShape(nearAt), bodyShape(nearAt), alone));
            let ownFar = 1.0 - ease(-10.0, g.uShadowSoft * 1.5, select(selfShape(farAt), bodyShape(farAt), alone));
            let ownFade = ease(-0.1, 0.9, local.y / g.uHalf.y) * 0.92 + 0.08;
            let ownOutside = mix(ease(-4.0, 14.0, mine), 1.0, g.uShadowFlush);
            let own = clamp((ownNear + ownFar) * g.uShadow * ownFade * ownOutside, 0.0, 0.85) * ease(0.0, 14.0, border);
            sh = mix(sh, own, stacked);
        }
    }
    var outsideCol = vec4(0.0, 0.0, 0.0, 1.0 - dim(1.0 - sh));
    if faced && bare {
        var shade = g.uFaceCast.z * (1.0 - faceEdge(caster(local - vec2(0.0, g.uFaceCast.x * g.uCssPx)) / (g.uFaceCast.y * g.uCssPx)));
        let d = dist / g.uCssPx;
        if d < 2.5 && g.uFaceLight.z > 0.0 {
            let e = 0.5 * g.uCssPx;
            let n = normalize(vec2(shape(local + vec2(e, 0.0)) - dist, shape(local + vec2(0.0, e)) - dist) + 1e-6);
            shade += (1.0 - shade) * faceHairline(backdrop(toUv(g.uCenter + local), 0.0), n, d, g.uDevicePx / g.uCssPx, g.uFaceLight.zw);
        }
        outsideCol = mix(outsideCol, vec4(0.0, 0.0, 0.0, shade), g.uFaceMore.x);
    }
    // Where the frame of a Card goes: all of the shape, or what came out of the body.
    var frameHere = 0.0;
    var frameOut = vec2(0.0, -1.0);
    if FRAME && g.uFrameOn.y > 0.0 {
        frameHere = g.uFrameOn.x;
        if g.uBlobShape.y > 0.0 { frameHere = max(g.uFrameOn.x, ease(-2.0, 8.0, bodyRect(local - vec2(g.uBodyX, 0.0), g.uCorners))); }
        if frameHere > 0.0 && dist > -18.0 * g.uCssPx && dist < 2.5 * g.uCssPx {
            let e = 0.5 * g.uCssPx;
            frameOut = normalize(vec2(shape(local + vec2(e, 0.0)) - shape(local - vec2(e, 0.0)), shape(local + vec2(0.0, e)) - shape(local - vec2(0.0, e))) + 1e-6);
            let line = frameHere * faceHairline(backdrop(toUv(g.uCenter + local), 0.0), frameOut, dist / g.uCssPx, g.uDevicePx / g.uCssPx, g.uFrame.zw);
            outsideCol = vec4(0.0, 0.0, 0.0, line) + outsideCol * (1.0 - line);
        }
    }

    // Glow (see below): its strength here. It stays inside the glass unless a halo is asked for
    // (uGlowHalo: 1 = around the body, 2 = around the blob; and how much).
    var glowAt = 0.0;
    if g.uGlow.w > 0.0 {
        let gd = (local - g.uGlow.xy) / max(g.uGlow.z, 1.0);
        glowAt = g.uGlow.w * exp(-dot(gd, gd));
        if g.uGlowHalo.x > 0.5 {
            // Past that edge it brightens the page the same way: the page's own colour at its
            // brightest, laid over just thick enough to lift the surface colour to L^(1 / (1 + halo)).
            var edgeDist: f32;
            if g.uGlowHalo.x > 1.5 { edgeDist = roundRect(local - g.uBlob.xy, g.uBlob.zw, g.uBlobShape.x); }
            else { edgeDist = bodyRect(local - vec2(g.uBodyX, 0.0), g.uCorners); }
            let halo = glowAt * g.uGlowHalo.y * exp(-max(edgeDist, 0.0) / 28.0) * ease(0.0, 14.0, border);
            let pageL = max(dot(g.uSurface, vec3(0.2126, 0.7152, 0.0722)), 1e-4);
            let pageMax = most3(g.uSurface);
            let over = clamp((pow(pageL, 1.0 / (1.0 + halo)) / pageL - 1.0) * pageMax / max(1.0 - pageMax, 1e-3), 0.0, 1.0);
            outsideCol = vec4(g.uSurface / max(pageMax, 1e-3) * over, over + outsideCol.a * (1.0 - over));
        }
    }

    // Outside the glass the shadow (and the halo) is the whole pixel: about half of every canvas
    // stops here, before the bevel, the bend and the light are worked out.
    if NEAR && g.uNearCount > 0.0 {
        // (Stacked, each casts its own shadow on both sides: see stacked above.)
        outsideCol *= select(share, mix(share, 1.0, stacked), stacked > 0.0);
        if cover <= 0.0 && !pre { return outsideCol * (1.0 - mask); }
    }
    if mask <= 0.0 && !pre { return outsideCol; }

    var faceBody = vec3(0.0);
    var faceShare = 1.0;
    if blends {
        faceShare = g.uFaceMore.x;
        if g.uBlobShape.y > 0.0 { faceShare *= 1.0 - ease(-2.0, g.uFaceMore.z, bodyRect(local - vec2(g.uBodyX, 0.0), g.uCorners)); }
    }
    if faced && faceShare > 0.0 && !(pre && blends) {
        let e = 0.5 * g.uCssPx;
        let n = normalize(vec2(shape(local + vec2(e, 0.0)) - shape(local - vec2(e, 0.0)), shape(local + vec2(0.0, e)) - shape(local - vec2(0.0, e))) + 1e-6);
        let halfMin = min(g.uHalf.x, g.uHalf.y);
        let pull = halfMin * g.uFaceBend.y * tabProfile(max(-dist, 0.0), clamp(g.uFaceBend.x * g.uCssPx, g.uCssPx, halfMin));
        var deep = 0.0;
        if !(pre || blends) { deep = frostDeep(dist); }
        var frost = vec3(0.0);
        if deep > 0.0 { frost = frostPicture(fc); }
        if deep < 1.0 {
            let at = g.uCenter + local;
            var here: vec3<f32>;
            if g.uFaceMore.y > 0.0 { here = faceFrost(at - n * pull, g.uFaceMore.y); } else { here = backdrop(toUv(at - n * pull), 0.0); }
            let parted = g.uFaceMade.x * pull / max(halfMin * g.uFaceBend.y, 1e-3);
            if parted > 0.001 {
                let red = at - n * pull * (1.0 - parted);
                let blue = at - n * pull * (1.0 + parted);
                if g.uFaceMore.y > 0.0 {
                    here.r = faceFrost(red, g.uFaceMore.y).r;
                    here.b = faceFrost(blue, g.uFaceMore.y).b;
                } else {
                    here.r = backdrop(toUv(red), 0.0).r;
                    here.b = backdrop(toUv(blue), 0.0).b;
                }
            }
            frost = mix(here, frost, deep);
        }
        if pre { return vec4(frost, 1.0); }
        var face = faceGlass(frost * (1.0 - g.uFaceBend.z), local, n, dist);
        faceBody = face;
        if g.uFaceAim >= 0.0 {
            // The light of a press is the kit's own (GLOW, LIGHT).
            var glow = glowAt;
            if g.uNearCount > 0.0 { glow = glow * ownLight + glowNear; }
            let faceL = max(faceLuma(face), 1e-4);
            face *= pow(faceL, 1.0 / (1.0 + glow)) / faceL;
            var white = 0.0;
            if g.uLight.w > 0.0 { white = g.uLight.w * max(1.0 - length(local - g.uLight.xy) / max(g.uLight.z, 1e-3), 0.0); }
            if g.uNearCount > 0.0 { white = white * ownLight + lightNear; }
            face = mix(face, vec3(1.0), min(white, 1.0));
            if !LIT || !blends { return mix(outsideCol, vec4(clamp(face, vec3(0.0), vec3(1.0)), 1.0), mask * cover); }
            faceBody = face;
        }
    }
    if !LIT { return vec4(0.0); }

    // The lighting belongs to the body. A melted blob takes none of it (no reflection, inner
    // shading, rim light or caustic): its face stays flat, and the light fades out where it begins.
    var lit = 1.0;
    if g.uBlobShape.y > 0.0 { lit = 1.0 - ease(-2.0, 8.0, bodyRect(local - vec2(g.uBodyX, 0.0), g.uCorners)); }
    // A blob with a glass of its own: its tint, frost and bend take over where the light leaves.
    let own = (1.0 - lit) * g.uBlobLine.z;
    let frostCover = mix(g.uFrost, g.uBlobMat.x, own);
    let frostBlur = mix(g.uFrostBlur, g.uBlobMat.y, own);
    let bendCurve = mix(g.uBendCurve, g.uBlobMat.z, own);
    let edgeBand = mix(g.uEdgeBand, g.uBlobMat.w, own);

    // Surface normal from the bevel height field.
    let e = 1.25 * scale;
    let h = height(local, bevel);
    let grad = vec2(height(local + vec2(e, 0.0), bevel) - h, height(local + vec2(0.0, e), bevel) - h) / e;
    let normal = normalize(vec3(-grad * 42.0 * scale, 1.0));
    let depth = clamp(1.0 - h, 0.0, 1.0);
    let edge = 1.0 - ease(0.0, bevel * edgeBand, -dist);
    let dir = normalize(vec2(shape(local + vec2(e, 0.0)) - dist, shape(local + vec2(0.0, e)) - dist) + 1e-6);

    var glass: vec3<f32>;
    if faced && !blends {
        // Under the kit's own light: everything below is what liquid glass gets.
        glass = faceBody;
    } else if TAB && g.uTab.x > 0.0 {
        glass = tabLens((local - vec2(g.uBodyX, 0.0)) / (g.uCssPx * g.uFaceCast.w));
    } else if BEND && g.uTextured > 0.5 && g.uBezel.x > 0.0 {
        // Bezel bend (Glisse's optics, MIT). uBezel: the bevel's width, the pull at the very edge
        // (design units), the zoom, and how far apart the colours are read along the pull.
        // The way in from the rim turns smoothly round each corner: that of a shape whose corners
        // are at least as round as the bevel is wide (the field; see uFieldRadius).
        let fd = field(local);
        let way = normalize(vec2(field(local + vec2(e, 0.0)) - fd, field(local + vec2(0.0, e)) - fd) + 1e-6);
        let x = clamp(-dist / g.uBezel.x, 0.0, 1.0);
        let pull = g.uBezel.y * (1.0 - sqrt((2.0 - x) * x));
        let middle = g.uCenter + vec2(g.uBodyX, 0.0);
        let base = middle + (local - vec2(g.uBodyX, 0.0)) / g.uBezel.z - way * pull;
        let spread = way * pull * g.uBezel.w;
        // (Read apart by under a fifth of a device px, the colours are one reading.)
        let split = dot(spread, spread) * g.uUnit * g.uUnit >= 0.04;
        if frostBlur > 0.0 && dist < frostReach {
            // Frosted: each colour gathers its own patch, where the weight of its readings lies.
            // (Deep in large glass it is read from the frost's own picture, as on every other bend.)
            let deep = frostDeep(dist);
            var frost = vec3(0.0);
            if deep > 0.0 { frost = frostPicture(fc); }
            if deep < 1.0 {
                var here: vec3<f32>;
                if split { here = vec3(frosted(base + spread * 0.7778, frostBlur).r, frosted(base, frostBlur).g, frosted(base - spread * 0.7778, frostBlur).b); }
                else { here = frosted(base, frostBlur); }
                frost = mix(here, frost, deep);
            }
            if pre { return vec4(frost, 1.0); }
            glass = frost;
        } else if split {
            // Seven readings along the bend: red weighted to the far end, blue to the near, green
            // between, each as soft as the readings are apart, so the colours run into each other.
            let wide = max(log2(max(length(spread) * g.uUnit / 3.0, 1.0)), 0.0);
            let a = backdrop(toUv(base + spread), wide);
            let b = backdrop(toUv(base + spread * 0.6667), wide);
            let c = backdrop(toUv(base + spread * 0.3333), wide);
            let d = backdrop(toUv(base), wide);
            let f = backdrop(toUv(base - spread * 0.3333), wide);
            let k_ = backdrop(toUv(base - spread * 0.6667), wide);
            let k = backdrop(toUv(base - spread), wide);
            glass = vec3(
                (a.r + b.r * 0.6667 + c.r * 0.3333) * 0.5,
                (b.g * 0.3333 + c.g * 0.6667 + d.g + f.g * 0.6667 + k_.g * 0.3333) / 3.0,
                (f.b * 0.3333 + k_.b * 0.6667 + k.b) * 0.5);
        } else {
            glass = backdrop(toUv(base), 0.0);
        }
        if g.uSaturation != 1.0 { glass = max(mix(vec3(dot(glass, vec3(0.2126, 0.7152, 0.0722))), glass, g.uSaturation), vec3(0.0)); }
    } else if BEND && g.uTextured > 0.5 && (g.uRadial.x > 0.0 || g.uRadial.y > 0.0) {
        // Radial bend, then frost: the old SVG card's rim.
        let ratio = radialRatio(dist);
        let sharpLod = max(g.uBlurShift, 0.0);
        if g.uFrostBlur > 0.0 && dist < frostReach {
            let deep = frostDeep(dist);
            var frost = vec3(0.0);
            if deep > 0.0 { frost = frostPicture(fc); }
            if deep < 1.0 { frost = mix(frostedRadial(local, dist, g.uFrostBlur * mix(1.0, g.uFrostEdge, pow(ratio, 1.3))), frost, deep); }
            if pre { return vec4(frost, 1.0); }
            glass = frost;
            if g.uFrostMix < 1.0 { glass = mix(bent(g.uCenter + local, radialBend(local, dist), g.uDisp * 0.35, sharpLod), frost, g.uFrostMix); }
        } else {
            glass = bent(g.uCenter + local, radialBend(local, dist), g.uDisp * 0.35, sharpLod);
        }
        if g.uSaturation != 1.0 { glass = max(mix(vec3(dot(glass, vec3(0.2126, 0.7152, 0.0722))), glass, g.uSaturation), vec3(0.0)); }
    } else if g.uTextured > 0.5 {
        // Refraction: magnify the middle, bend inwards at the rim, split colours slightly.
        // A lens with square corners (uBand > 0) bends deeper than its corner radius. The
        // bend then follows a shape whose corners are at least that round: on the real
        // shape its direction would break along the diagonals. Mask and light keep the real shape.
        var bendEdge = edge;
        var bendDir = dir;
        if g.uBand > 0.0 {
            let fd = field(local);
            bendDir = normalize(vec2(field(local + vec2(e, 0.0)) - fd, field(local + vec2(0.0, e)) - fd) + 1e-6);
            bendEdge = 1.0 - ease(0.0, g.uBand, -fd);
        }
        let magnified = local / (g.uMag * h + 1.0);
        let bend = -bendDir * refract_ * pow(bendEdge, bendCurve);
        let split = g.uDisp * 0.35 * (1.0 - own);
        let lod = max(mix(g.uBlurCenter, g.uBlurEdge, pow(bendEdge, 1.3)) + blurShift, 0.0);
        let at = g.uCenter + magnified;
        if frostBlur > 0.0 && dist < frostReach {
            // Frosted (inside the glass only: outside, nothing of it shows). The frost hides the
            // colour split, so one bent point is enough; uFrostMix lets the sharp bend show through.
            let deep = frostDeep(dist);
            var frost = vec3(0.0);
            if deep > 0.0 { frost = frostPicture(fc); }
            if deep < 1.0 { frost = mix(frosted(at + bend, frostBlur * mix(1.0, g.uFrostEdge, pow(bendEdge, 1.3))), frost, deep); }
            if pre { return vec4(frost, 1.0); }
            glass = frost;
            if g.uFrostMix < 1.0 { glass = mix(bent(at, bend, split, lod), frost, g.uFrostMix); }
        } else {
            glass = bent(at, bend, split, lod);
        }
        // Vibrancy: what shows through, more (or less) saturated; a blob's own glass has its own.
        let vivid = mix(g.uSaturation, g.uBlobLook.w, own);
        if vivid != 1.0 { glass = max(mix(vec3(dot(glass, vec3(0.2126, 0.7152, 0.0722))), glass, vivid), vec3(0.0)); }
    } else {
        // Tinted glass: its own colour in the middle, thinning towards the rim.
        glass = mix(g.uSurface, g.uColor, 1.0 - edge * g.uEdgeClear);
    }

    // (The frost's own pass ends here: where there is no frost, its picture is empty.)
    if pre { return vec4(0.0); }

    // Top reflection.
    let top = ((1.0 - ease(-0.05, 0.75, ny)) * (1.0 - nx * 0.12) * g.uTopRefl * 0.6 + g.uTopBase) * lit;
    let topDim = dim3(1.0 - vec3(1.0, 1.0, 0.72) * top);
    glass *= topDim;
    let seenThrough = glass;

    // Frosted resting state: a still lens is the flat highlight colour.
    glass = mix(glass, mix(g.uColor, g.uBlobLook.rgb, own), frostCover * step(0.5, g.uTextured));
    if blends && g.uFaceAim < 0.0 { glass = mix(glass, faceBody, faceShare); }
    // Melted into a neighbour (COHESION), the glass turns into that one's tint or colour across the
    // bridge. Clear glass beside tinted turns all the way by the line, for the tinted side cannot
    // draw what lies behind: that one keeps its own look, and the clear side meets it there.
    var mirrorShare = 1.0;
    if NEAR && g.uNearCount > 0.0 {
        var sumLook = glass;
        var sumW = 1.0;
        var sumMirrors = 1.0;
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            let clearNear = g.uNearLook[i].y > 0.5;
            let t = select(select(min(1.0, 2.0 * nearT[i]), 0.0, clearNear), nearT[i], clearNear == (g.uTextured > 0.5));
            let w = t / max(1.0 - t, 1e-4);
            let look = select(mix(g.uSurface, g.uNearTint[i].rgb, 1.0 - edge * g.uEdgeClear) * topDim, mix(seenThrough, g.uNearTint[i].rgb, g.uNearTint[i].a), clearNear);
            sumLook += w * look;
            sumW += w;
            sumMirrors += w * g.uNearMirror[i].w;
        }
        glass = sumLook / sumW;
        // What it mirrors is shared the same way: towards tinted glass, which mirrors nothing, it fades
        // out. Each canvas mirrors its own picture of the surroundings, so the mirror fades out across
        // the bridge too, to nothing on the line: the middle of one body mirrors nothing anyway.
        mirrorShare = sumMirrors / sumW;
        for (var i = 0; i < 4; i++) {
            if f32(i) >= g.uNearCount { break; }
            mirrorShare *= 1.0 - 4.0 * nearT[i] * (1.0 - nearT[i]);
        }
    }

    // Inner shading: just inside the rim, a wide band on the left, a deep ring.
    let up = clamp(-dir.y, 0.0, 1.0);
    let right = clamp(dir.x, 0.0, 1.0);
    let left = clamp(-dir.x, 0.0, 1.0);
    let down = clamp(dir.y, 0.0, 1.0);
    let inner = g.uInner * lit;
    let innerBand = ease(bevel * -0.19, bevel * -0.024, dist);
    glass *= dim(1.0 - innerBand * (up + left * 0.6 + right * 0.3 + down * 0.15) * inner * 2.2);
    let deepBand = ease(bevel * -0.73, bevel * -0.13, dist);
    glass *= dim(1.0 - deepBand * left * inner * 2.0);
    let hx = (dist + bevel * 0.45) / (bevel * 0.26);
    let ring = exp(-hx * hx);
    glass *= dim(1.0 - ring * (right * 0.9 + up * 0.5 + left * 0.4 + down * 0.3) * inner * 1.5);

    // Rim light + fresnel; leans a little towards the cursor when there is one.
    let fresnel = pow(clamp(1.0 - normal.z, 0.0, 1.0), 6.0);
    let rimW = max(g.uDevicePx * 1.1, scale) * g.uRimWidth;
    let rimLine = 1.0 - ease(0.0, rimW * 1.6, abs(dist + rimW * 1.8));
    let fall = exp(-(ly / (30.0 * scale)) * (ly / (30.0 * scale)));
    let studio = right * right * fall * 0.9 + down * down * 0.2 + left * left * 0.55;
    let lightCos = dot(dir, lightDir);
    let facing = clamp(lightCos, 0.0, 1.0);
    let away = clamp(-lightCos, 0.0, 1.0);
    let aimed = facing * facing * 0.9 + away * away * 0.55;
    let lean = g.uLightMix * 0.4;
    let rimDir = mix(studio, aimed, lean);
    let front = mix(right, facing, lean);
    let back = mix(left, away, lean);
    // What this point of the glass mirrors. The bevel is a curved mirror: its very edge looks far
    // out, the way the rim faces there, and the look shortens with depth, down to nothing at the
    // band's inner end (uMirror.z). So a neighbour's picture is squeezed into the rim, deepest
    // where it is nearest and thinner as the rim turns away from it: a crescent on a round glass,
    // on a pill a band that tapers round the ends. Each point gathers a soft patch of the
    // surroundings (uSoft wide) at three places along its look, so the picture has no hard edge.
    // What the glass lies on is gathered the same way on the rim's inner side, as far in as the
    // look goes out (no further than the glass's shorter half): the mirror shows what differs from
    // that, so a picture the glass lies on is not taken for a neighbour. It counts once it differs
    // from the page's surface by more than a neighbour's colour can reach in through those soft
    // patches (uUnder: from where, and where in full): on a plain page it is the surface itself.
    let into = clamp(-dist / mirrorShape.x, 0.0, 1.0);
    let look = mirrorShape.y * (1.0 - into);
    let rimAt = g.uCenter + local - dir * dist;
    let across = vec2(-dir.y, dir.x) * mirrorShape.z * 0.7;
    let mirrors = g.uMirror.x + g.uMirror.y > 0.0 && into < 1.0;
    let inside = min(g.uHalf.x, g.uHalf.y);
    var seen = vec3(0.0);
    var under = select(g.uSurface, vec3(0.0), mirrors);
    for (var i = 0; i < 3; i++) {
        let ahead = look * (0.4 + 0.3 * f32(i));
        let at = rimAt + dir * ahead;
        seen += (around(at, mirrorShape.z) * 0.4 + around(at + across, mirrorShape.z) * 0.3 + around(at - across, mirrorShape.z) * 0.3) * g.uSeen[i];
        if mirrors {
            let below = rimAt - dir * min(ahead, inside);
            under += (around(below, mirrorShape.z) * 0.4 + around(below + across, mirrorShape.z) * 0.3 + around(below - across, mirrorShape.z) * 0.3) * g.uSeen[i];
        }
    }
    let lies = abs(under - g.uSurface);
    under = mix(g.uSurface, under, ease(g.uUnder.x, g.uUnder.y, most3(lies)));
    // The light is white where it lands; the far side and the bottom are lit by what bounces back
    // from the surroundings, and take their colour (white from anything dark or grey).
    let seenMax = most3(seen);
    let bounce = mix(vec3(1.0), seen / max(seenMax, 1e-3), ease(0.08, 0.5, seenMax) * g.uBounce.y);
    var rimCol = mix(vec3(1.0), bounce, down * 0.6);
    rimCol = mix(rimCol, bounce * g.uBounce.x, back * 0.85);
    glass += rimCol * (rimLine * rimDir * g.uRim + fresnel * front * g.uFresnel * step(0.001, g.uRim)) * lit;

    // Reflection: the rim mirrors what differs from what the glass lies on (the page's surface, or
    // the picture under it). A neighbour of another colour shows on the rim that faces it; a darker
    // one dims it a little. What lies under the glass itself shows through it and is mirrored
    // nowhere: the tint covers the glass to its edge.
    // (uMirror: on the line, in the band inside it, that band's depth, the dimming. uSeen.w: the gain.)
    // much: how far what is seen differs from what is under; hue: that difference at full strength.
    let differs = (seen - under) * g.uSeen.w;
    var much = most3(abs(differs));
    let hue = differs / max(much, 1e-4);
    much = min(much, 1.0);
    // On the rim it is the rim light's own line, no thicker; the band begins inside that line.
    let band = pow(1.0 - into, g.uFall) * g.uMirror.y * ease(0.0, rimW * 1.8, -dist);
    let mirror = min(lit * max(rimLine * g.uMirror.x, band), 1.0) * much * mirrorShare;
    // What it lacks of the colour under the glass is taken out of the glass; then the glass is
    // lifted towards the neighbour's colour: dark glass mirrors it on any page.
    glass *= 1.0 - max(-hue, vec3(0.0)) * mirror * g.uMirror.w;
    glass += max(clamp(under + hue, vec3(0.0), vec3(1.0)) - glass, vec3(0.0)) * mirror;

    // Glow: light let in at one point, fading smoothly with distance. It brightens whatever glass
    // is near, evenly from the middle to the rim, a melted blob included (the halo is above),
    // unless the light is kept to the body (uGlowBlob: how much of it the blob takes).
    // Melted, the light of a press on a neighbour runs on into this side of the bridge.
    let glassL = max(dot(glass, vec3(0.2126, 0.7152, 0.0722)), 1e-4);
    var glowHere = glowAt * mix(g.uGlowBlob, 1.0, lit);
    if g.uNearCount > 0.0 { glowHere = glowHere * ownLight + glowNear; }
    glass *= pow(glassL, 1.0 / (1.0 + glowHere)) / glassL;

    // Pointer light (LIGHT): white laid over the glass, strongest where the press landed and falling
    // off evenly to nothing at its radius. (uLight: its centre, its radius, how white.)
    var white = 0.0;
    if g.uLight.w > 0.0 { white = g.uLight.w * max(1.0 - length(local - g.uLight.xy) / max(g.uLight.z, 1e-3), 0.0); }
    if g.uNearCount > 0.0 { white = white * ownLight + lightNear; }
    if white > 0.0 { glass = mix(glass, vec3(1.0), min(white, 1.0)); }

    // Caustic: warm light gathering inside the bottom edge.
    glass += vec3(1.0, 0.92, 0.86) * ease(0.72, 0.98, depth) * down * g.uCaustic * lit;

    // Bordered body (outline buttons): a flat line just inside the edge.
    glass = mix(glass, lineColor, ease(-lineWidth - aa, -lineWidth + aa, dist) * lineAlpha);
    // An outline on the very edge, over that line: what is left of the line shows just inside it.
    if g.uOutlineWidth > 0.0 { glass = mix(glass, g.uOutline.rgb, ease(-g.uOutlineWidth - aa, -g.uOutlineWidth + aa, dist) * g.uOutline.a); }
    // The light on a bezel's rim (Glisse's, as iOS draws it): a line brightest at the very edge
    // and gone 1.22px in, slightly bowed. A light from the upper left lights the left side and the
    // top, its echo the right side and the bottom; it fades out over the corners between and is a
    // little wider on the two it faces.
    if g.uBezelShine > 0.0 {
        let toLight = abs(dir.x + dir.y);
        let along = max(-dist, 0.0) / (1.22 * g.uCssPx * sqrt(max(1.0, toLight)));
        if along < 1.0 { glass = mix(glass, vec3(1.0), g.uBezelShine * pow(min(1.0, toLight), 1.5) * (1.0 - pow(along, 1.5))); }
    }
    // ...and the line of a blob with its own glass, in its own shade.
    glass = mix(glass, vec3(g.uBlobLine.w), ease(-g.uBlobLine.x - aa, -g.uBlobLine.x + aa, dist) * g.uBlobLine.y * own);
    if frameHere > 0.0 && dist > -18.0 * g.uCssPx {
        let px_ = g.uDevicePx / g.uCssPx;
        let d = dist / g.uCssPx;
        var framed = faceFinish(clamp(glass, vec3(0.0), vec3(1.0)), frameOut, d, px_, g.uFrame.xy, 0.0);
        // Colour brighter than what is under the rim spills onto it, as on the Card. (It is read from
        // the glass's own picture of the page, so from no further off than that has room for.)
        if d > -12.0 {
            let wash = 1.0 + min(d, 0.0) / 12.0;
            let rim = g.uCenter + local - frameOut * dist;
            let ray = frameOut * 24.0 * g.uCssPx;
            let lod = log2(max(12.0 * g.uCssPx * g.uUnit, 1.0));
            let nearby = 0.4 * backdrop(toUv(rim + ray * 0.33), lod) + 0.35 * backdrop(toUv(rim + ray * 0.66), lod) + 0.25 * backdrop(toUv(rim + ray), lod);
            let delta = max(nearby - backdrop(toUv(rim), lod), vec3(0.0));
            let peak = most3(delta);
            let tone = most3(nearby) - least3(nearby);
            if peak > 0.0 && tone > 0.008 {
                let line = faceLine(-d, 1.2, px_) / max(faceCover(d, px_), 1e-4);
                framed += (1.0 - framed) * delta * inverseSqrt(0.05 + peak) * ease(0.008, 0.075, tone) * (0.3 * wash * wash + 0.76 * line);
            }
        }
        glass = mix(glass, framed, frameHere);
    }
    if blends && g.uFaceAim >= 0.0 { glass = mix(glass, faceBody, faceShare); }
    let col = mix(outsideCol, vec4(clamp(glass, vec3(0.0), vec3(1.0)), 1.0), mask * cover);
    // Front layer (selected labels) sits on the frosted pill and fades as the lens clears.
    let fg = textureSampleLevel(uFront, smooth_, fc / g.uSize, 0.0) * mask * cover * g.uFrost * step(0.5, g.uTextured);
    return fg + col * (1.0 - fg.a);
}
