/* Split view cue: a bar under the strip above each page, accented over the focused one. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h } = U;

  let bars = null;

  function place(bar, extent, focused) {
    bar.hidden = !extent;
    if (!extent) return;
    bar.style.left = extent[0] + 'px';
    bar.style.width = extent[1] + 'px';
    bar.classList.toggle('focus', focused);
  }

  C.split = {
    render(S) {
      if (!bars) {
        bars = { left: h('div', { class: 'splitbar', hidden: true }), right: h('div', { class: 'splitbar', hidden: true }) };
        document.getElementById('strip').append(bars.left, bars.right);
      }
      const sp = S.split && S.split.shown ? S.split : null;
      place(bars.left, sp && sp.left_px, !!sp && sp.focus === 'left');
      place(bars.right, sp && sp.right_px, !!sp && sp.focus === 'right');
    },
  };
})();
