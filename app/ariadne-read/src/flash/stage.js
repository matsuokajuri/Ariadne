// 放动画，把状态说给外面听（`told` 是外面给的）。
const player = window.RufflePlayer.newest().createPlayer();
document.body.append(player);
const api = player.ruffle();
let level = 1;
let going = true;

const say = (what) => told(JSON.stringify(what));
const failed = (e) => say({ failed: String(e?.message ?? e ?? '') });

// 靠处理器画的时候它会弹出一个框。
if (inner) {
    inner.openHardwareAccelerationModal = () => {};
    // 停着的时候中间那个大按钮也不要，怎么放由外面定。
    inner.playButton?.remove();
    const panic = inner.panic.bind(inner);
    inner.panic = (e) => {
        failed(e);
        return panic(e);
    };
}

player.addEventListener('loadedmetadata', () => {
    api.volume = level;
    // 没点过也收得到按键。它认的是得到焦点的那一下，而且要等这件事说完了才听得见。
    setTimeout(() => {
        inner?.container.blur();
        inner?.container.focus({ preventScroll: true });
    });
    const m = api.metadata;
    say({ ready: true, frames: m.numFrames, rate: m.frameRate, w: m.width, h: m.height });
    // 打开以后不自动放的，也要有第一帧看。
    if (!going) onward(false);
});

// 指着按钮时是手形。
let shape = '';
setInterval(() => {
    const seen = getComputedStyle(inner?.container.querySelector('canvas') ?? player).cursor;
    if (seen != shape) {
        shape = seen;
        say({ cursor: seen });
    }
}, 60);

const loud = (v) => {
    level = v;
    api.volume = v;
};
const run = (on) => {
    going = on;
    if (on) api.resume();
    else if (api.metadata) api.suspend();
};
// 停着往后走一帧：整个动画都走，里面套着的也一样。
const onward = (asked = true) => {
    if (!api.metadata) return;
    hasten = {
        by: 1000 / (api.metadata.frameRate || 24) + 0.01,
        before: () => api.resume(),
        after: () => {
            api.suspend();
            if (asked) say({ stepped: true });
        },
    };
};
// 往前退一帧，只有主时间轴能退；用的是右键菜单里的命令，`words` 是“前进”“后退”的各种译名。
const backward = async (words) => {
    const menu = () => inner?.instance?.prepare_context_menu() ?? [];
    const all = menu();
    const at = all.findIndex(
        (i, n) => n && words.back.includes(i?.caption) && words.forward.includes(all[n - 1]?.caption),
    );
    const can = at >= 0 && all[at].enabled !== false;
    if (!can) return say({ stepped: false });
    // 命令不是当场就做的。
    const act = async (n) => {
        await inner.instance.run_context_menu_callback(n);
        await new Promise((r) => setTimeout(r));
    };
    await act(at);
    // 退了一帧，主时间轴就停住不走了；原来在走的，用“播放”那一条（排在后退、倒带、前进上面）让它接着走。
    const on = at - 3;
    if (all[on]?.checked && !menu()[on]?.checked) await act(on);
    // 停着的时候不会自己重画：放一下，钟不走。
    hasten = {
        by: 0,
        before: () => {
            again();
            api.resume();
        },
        after: () => {
            api.suspend();
            say({ stepped: true });
        },
    };
};
// 它要的别的文件照它自己所在的文件夹找。
const play = (url) => api.load({ url, base: url.slice(0, url.lastIndexOf('/') + 1) }).catch(failed);
