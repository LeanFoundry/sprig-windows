/* Chrome strip entry: state dispatch, window controls, drag region, window.sprig handlers. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = U.chrome;
  const { icon, post } = U;

  C.S = { tabs: [], extensions: [], downloads: [], spaces: [], prompt: null, zoom: 100 };
  let lastStripH = 0;

  function applyShell(S) {
    const root = document.documentElement;
    if (S.theme) U.theme(S.theme);
    if (S.accent) U.setAccent(S.accent);
    root.dataset.maximized = S.maximized ? 'true' : 'false';
    const max = document.getElementById('wc-max');
    const mode = S.maximized ? 'wrestore' : 'wmax';
    if (max.dataset.mode !== mode) {
      max.dataset.mode = mode;
      max.innerHTML = icon(mode);
      max.title = max.ariaLabel = S.maximized ? 'Restore' : 'Maximize';
    }
    const h = document.getElementById('strip').offsetHeight;
    if (h !== lastStripH) { lastStripH = h; post({ cmd: 'strip', height: h }); }
  }

  C.renderAll = function () {
    const S = C.S;
    applyShell(S);
    C.tabs.render(S);
    C.address.render(S);
    C.panels.render(S);
    C.split.render(S);
  };

  function boot() {
    C.buildDom();
    C.initPop();
    C.tabs.init();
    C.address.init();
    C.panels.init();

    const $ = (id) => document.getElementById(id);
    $('wc-min').addEventListener('click', () => post({ cmd: 'minimize' }));
    $('wc-max').addEventListener('click', () => post({ cmd: 'maximize' }));
    $('wc-close').addEventListener('click', () => post({ cmd: 'close' }));

    // Drag region: empty tab-row space.
    const isEmpty = (t) => t === $('tabrow') || t === $('drag') || t === $('tabs-scroll') || t === $('tabs');
    $('tabrow').addEventListener('mousedown', (e) => { if (e.button === 0 && isEmpty(e.target)) { e.preventDefault(); post({ cmd: 'drag' }); } });
    $('tabrow').addEventListener('dblclick', (e) => { if (isEmpty(e.target)) post({ cmd: 'maximize' }); });
    $('catcher').addEventListener('pointerdown', () => C.pop.closeAll());
    document.addEventListener('contextmenu', (e) => { if (!e.target.closest('.tab')) e.preventDefault(); });

    U.define({
      state(s) {
        Object.assign(C.S, s);
        C.renderAll();
      },
      suggestions(p) { C.address.suggestions(p); },
      overlay() { /* height is 100vh; nothing to do */ },
      dismiss() { C.pop.closeAll(); },
      focusAddress() { C.address.focus(); },
      blurAddress() { C.address.blur(); },
      find(p) { if (p && p.open === false) C.find.close(); else C.find.open(); },
      findResult(p) { C.find.result(p); },
      switcher(p) { C.switcher.show(p || {}); },
      switcherMove(i) { C.switcher.move(i); },
      switcherClose() { C.switcher.close(); },
      placeTab(p) { C.tabs.place(p); },
      dragGhost(p) { C.tabs.ghost(p); },
    });

    C.renderAll();
    post({ cmd: 'ready' });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
