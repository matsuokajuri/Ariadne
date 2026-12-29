// 等网页看到窗口变了：自己也观察一次，轮到自己的时候，网页的观察者已经先收到了。
(() => {
  window.dispatchEvent(new Event('scroll'));
  let left = 60;
  return new Promise(done => {
    const end = v => { left = 0; done(v); };
    const step = () => { if (left > 0 && --left == 0) done(0); else if (left > 0) requestAnimationFrame(step); };
    requestAnimationFrame(() => {
      try {
        new IntersectionObserver((e, own) => {
          own.disconnect();
          requestAnimationFrame(() => end(1));
        }).observe(document.documentElement);
      } catch {
        // 网页把它换成了别的：等够那么多帧就算了。
      }
      step();
    });
  });
})()
