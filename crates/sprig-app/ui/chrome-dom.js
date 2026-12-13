/* Builds the static skeleton of the strip. Loaded before the other chrome modules. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h, icon } = U;

  function ibtn(id, ic, label, extra) {
    return h('button', Object.assign({ id, class: 'ibtn', title: label, 'aria-label': label, html: icon(ic) }, extra));
  }

  C.buildDom = function () {
    const wc = (id, ic, label) => h('button', { id, title: label, 'aria-label': label, tabindex: '-1', html: icon(ic) });
    // The address field lives inside the active tab; chrome-tabs.js moves it there on each render.
    C.fieldEl = h('div', { id: 'field' },
      h('button', { id: 'field-icon', class: 'field-icon', tabindex: '-1' }),
      h('span', { id: 'field-title', class: 'ftitle' }),
      h('input', { id: 'addr', type: 'text', spellcheck: 'false', autocomplete: 'off', placeholder: 'Search or enter address', 'aria-label': 'Address' }),
      h('button', { id: 'star', class: 'field-icon', tabindex: '-1', hidden: true }));
    document.body.append(
      h('div', { id: 'strip' },
        h('div', { id: 'tabrow' },
          h('button', { id: 'space-chip', hidden: true, title: 'Spaces' }),
          h('div', { id: 'tabs-scroll' }, h('div', { id: 'tabs', role: 'tablist' })),
          ibtn('newtab', 'plus', 'New tab'),
          h('div', { id: 'drag' })),
        h('div', { id: 'tools' },
          ibtn('back', 'back', 'Back'),
          ibtn('forward', 'forward', 'Forward'),
          ibtn('reload', 'reload', 'Reload'),
          h('button', { id: 'dl-btn', class: 'ibtn', hidden: true, title: 'Downloads', 'aria-label': 'Downloads' }),
          h('div', { id: 'exts' }),
          ibtn('ext-btn', 'puzzle', 'Extensions', { hidden: true }),
          ibtn('menu-btn', 'dots', 'Menu')),
        h('div', { id: 'wc' }, wc('wc-min', 'wmin', 'Minimize'), wc('wc-max', 'wmax', 'Maximize'), wc('wc-close', 'wclose', 'Close'))),
      h('div', { id: 'layer', hidden: true }, h('div', { id: 'catcher', hidden: true })));
  };
})();
