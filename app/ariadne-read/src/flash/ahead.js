// 赶在 Ruffle 前面跑：它把播放器的内部对象收在一张私有的表里，存进去的时候记下来，
// 逐帧前进、后退要用。
let inner = null;
{
    const set = WeakMap.prototype.set;
    WeakMap.prototype.set = function (key, value) {
        if (value && typeof value.ensureFreshInstance == 'function') inner = value;
        return set.call(this, key, value);
    };
}
// Ruffle 只在走了一帧，或者看到画布的大小、像素的比例变了的时候重画。要它不走帧也重画，
// 就把比例拨动一点点，画布还是原来那么多像素。
let again = null;
{
    const real = Object.getOwnPropertyDescriptor(window, 'devicePixelRatio').get;
    let extra = 0;
    Object.defineProperty(window, 'devicePixelRatio', {
        configurable: true,
        get: () => real.call(window) + extra,
    });
    again = () => {
        extra = extra ? 0 : 1e-6;
    };
}
// Ruffle 照着每次刷新的时刻算该走几帧。要它只走一帧，就在下一次刷新时把钟拨快一帧。
let hasten = null;
{
    const ask = window.requestAnimationFrame.bind(window);
    let ahead = 0;
    let last = 0;
    window.requestAnimationFrame = (f) =>
        ask((t) => {
            const once = hasten;
            hasten = null;
            if (once) ahead = last + once.by - t;
            last = t + ahead;
            once?.before();
            f(last);
            once?.after();
        });
}
// 声音从哪个设备出来：照名字找，找不到就跟着系统。
const speakers = { all: [], id: '' };
{
    const aim = (c) => c.setSinkId?.(speakers.id).catch(() => {});
    window.AudioContext = class extends AudioContext {
        constructor(...how) {
            super(...how);
            speakers.all.push(this);
            if (speakers.id) aim(this);
        }
    };
    speakers.pick = async (name) => {
        const all = name ? await navigator.mediaDevices.enumerateDevices() : [];
        const out = all.filter((d) => d.kind == 'audiooutput' && !/^(default|communications)$/.test(d.deviceId));
        // USB 设备的名字后面还跟着编号。
        const own = out.find((d) => d.label == name) ?? out.find((d) => d.label.startsWith(`${name} (`));
        speakers.id = own?.deviceId ?? '';
        speakers.all.forEach(aim);
    };
}
// 大文件一次给不完，说好分成几段，在这里一段段要来，接成一个。
{
    const ask = window.fetch.bind(window);
    window.fetch = async (what, how) => {
        const first = await ask(what, how);
        const parts = +first.headers.get('X-Parts');
        if (!(parts > 1)) return first;
        const bytes = async (r) => new Uint8Array(await r.arrayBuffer());
        let next = 0;
        const all = new ReadableStream({
            async pull(to) {
                const r = next ? await ask(`${first.url}?~part=${next}`) : first;
                to.enqueue(await bytes(r));
                next += 1;
                if (next == parts) to.close();
            },
        });
        const whole = new Response(all, { headers: first.headers });
        Object.defineProperty(whole, 'url', { value: first.url });
        return whole;
    };
}
window.RufflePlayer = {
    config: {
        publicPath: '/~/',
        polyfills: false,
        autoplay: 'on',
        unmuteOverlay: 'hidden',
        splashScreen: false,
        contextMenu: 'off',
        showSwfDownload: false,
        warnOnUnsupportedContent: false,
        upgradeToHttps: false,
        allowScriptAccess: false,
        allowFullscreen: false,
        // 旁边的文件能读，网页地址打不开。
        allowNetworking: 'internal',
        openUrlMode: 'deny',
        letterbox: 'on',
        quality: 'high',
        // 没有带字体的文字用这台电脑上的字体写。
        deviceFontRenderer: 'canvas',
        logLevel: 'error',
    },
};
