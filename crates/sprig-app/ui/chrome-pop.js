/* Popup manager. Every popup surface lives in #layer; the overlay message carries one rect per
   visible surface, and is re-posted whenever a surface appears, moves, resizes or goes away. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  // Each popup is cut out of the page by a window region, which has no partial transparency: a
  // shadow cannot blend with the page under it, so the cutout is the popup's exact rounded outline.

  const list = new Map(); // name -> {name, el, opts}
  let posted = null; // last posted rects JSON, null when overlay is closed
  let queued = false;
  const ro = window.ResizeObserver ? new ResizeObserver(schedule) : null;

  function layer() { return document.getElementById('layer'); }

  function rects() {
    const out = [];
    for (const p of list.values()) {
      const r = p.el.getBoundingClientRect();
      if (r.width < 1 || r.height < 1) continue;
      const radius = parseFloat(getComputedStyle(p.el).borderTopLeftRadius) || 0;
      out.push([r.left, r.top, r.width, r.height, radius].map((v) => Math.round(v * 100) / 100));
    }
    return out;
  }

  function flush() {
    queued = false;
    if (!list.size) {
      if (posted !== null) { posted = null; U.post({ cmd: 'overlay', open: false }); }
      return;
    }
    const r = rects();
    const j = JSON.stringify(r);
    if (j !== posted) { posted = j; U.post({ cmd: 'overlay', open: true, rects: r }); }
  }

  function schedule() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(flush);
  }

  function place(p) {
    if (p.opts.place) p.opts.place(p.el);
    // keep inside the viewport horizontally
    const w = p.el.offsetWidth;
    const left = parseFloat(p.el.style.left);
    if (!isNaN(left) && left + w > window.innerWidth - 4) p.el.style.left = Math.max(4, window.innerWidth - 4 - w) + 'px';
  }

  const Pop = {
    list,
    has: (n) => list.has(n),
    get: (n) => list.get(n),
    /* opts: {place(el), keep(target)->bool, onClose(), persistent} */
    show(name, el, opts) {
      opts = opts || {};
      Pop.close(name);
      if (!opts.persistent) for (const p of [...list.values()]) if (!p.opts.persistent && !p.opts.coexist) Pop.close(p.name);
      el.classList.add('pop');
      const p = { name, el, opts };
      list.set(name, p);
      layer().hidden = false;
      layer().appendChild(el);
      place(p);
      if (ro) ro.observe(el);
      syncCatcher();
      schedule();
      return el;
    },
    close(name) {
      const p = list.get(name);
      if (!p) return false;
      list.delete(name);
      if (ro) ro.unobserve(p.el);
      p.el.remove();
      if (!list.size) layer().hidden = true;
      syncCatcher();
      schedule();
      if (p.opts.onClose) p.opts.onClose();
      return true;
    },
    /* Close every popup except persistent ones (the find bar) unless `all`. */
    closeAll(all) {
      for (const p of [...list.values()]) if (all || !p.opts.persistent) Pop.close(p.name);
    },
    /* True if the target belongs to an open popup or its declared opener. */
    owns(target) {
      for (const p of list.values()) {
        if (p.el.contains(target)) return true;
        if (p.opts.keep && p.opts.keep(target)) return true;
      }
      return false;
    },
    refresh: schedule,
    place() { for (const p of list.values()) place(p); schedule(); },
    anyExclusive() { for (const p of list.values()) if (!p.opts.persistent) return true; return false; },
  };

  function syncCatcher() {
    document.getElementById('catcher').hidden = !Pop.anyExclusive();
  }

  C.pop = Pop;

  window.addEventListener('resize', () => Pop.place());

  C.initPop = function () {
    // A pointer down anywhere in the strip (or the catcher) outside an open popup closes it.
    document.addEventListener('pointerdown', (e) => {
      if (!Pop.anyExclusive()) return;
      if (Pop.owns(e.target)) return;
      for (const p of [...list.values()]) if (!p.opts.persistent) Pop.close(p.name);
    }, true);
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && !e.defaultPrevented) {
        const open = [...list.values()].filter((p) => !p.opts.persistent && !p.opts.noEsc);
        if (open.length) { open.forEach((p) => Pop.close(p.name)); e.preventDefault(); }
      }
    });
  };
})();
