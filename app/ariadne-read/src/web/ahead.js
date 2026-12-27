// 赶在网页自己的脚本前面跑：不让它打印，记下它还有没有要画的。
(() => {
  window.print = () => {};
  const { requestAnimationFrame: raf, cancelAnimationFrame: caf, setTimeout: later, setInterval: every, clearTimeout: never } = window;
  const frames = new Set();
  const timers = new Set();
  // 计时器里再定的计时器是第几层：一直接着定下去的是时钟之类，不用等它。
  let depth = 0;
  window.requestAnimationFrame = f => {
    const id = raf.call(window, t => {
      frames.delete(id);
      f(t);
    });
    frames.add(id);
    return id;
  };
  window.cancelAnimationFrame = id => {
    frames.delete(id);
    caf.call(window, id);
  };
  window.setTimeout = (f, wait, ...args) => {
    const own = depth + 1;
    const run = (...a) => {
      timers.delete(id);
      const before = depth;
      depth = own;
      try {
        return typeof f == 'function' ? f(...a) : (0, eval)(String(f));
      } finally {
        depth = before;
      }
    };
    const id = later.call(window, run, wait, ...args);
    if (!(wait > 3000) && own < 8) timers.add(id);
    return id;
  };
  // 隔得很短的多半在画动画，隔一秒的是钟。
  window.setInterval = (f, wait, ...args) => {
    const id = every.call(window, f, wait, ...args);
    if (!(wait > 200)) timers.add(id);
    return id;
  };
  window.clearTimeout = window.clearInterval = id => {
    timers.delete(id);
    never.call(window, id);
  };
  Object.defineProperty(window, '__ariadne', { value: () => frames.size + timers.size });
})();
