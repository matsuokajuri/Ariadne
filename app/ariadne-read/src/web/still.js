// 还有没有东西在变；正在播的淡入、滑入直接到头。
(() => {
  let moving = 0;
  for (const a of document.getAnimations()) {
    if (a.playState != 'running') continue;
    try {
      a.finish();
      moving = 1;
    } catch {
      // 一直循环的到不了头。
    }
  }
  const all = [...document.scripts].length;
  const fonts = document.fonts.status == 'loaded';
  const more = window.__ariadne ? window.__ariadne() : 0;
  return [fonts ? 1 : 0, moving || (all && more) ? 1 : 0, all ? 1 : 0, document.documentElement.scrollHeight];
})()
