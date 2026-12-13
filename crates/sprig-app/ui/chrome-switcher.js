/* Tab switcher (recent / search) and the find bar. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h, icon, post } = U;

  /* ---- switcher ---- */
  let sw = null; // {mode, all, shown, sel, listEl, input}

  function favNode(it) {
    const wrap = h('span', { class: 'fav' });
    const fb = () => h('span', { html: icon('globe', 14), style: { color: 'var(--faint)' } });
    if (it.favicon) {
      const img = h('img', { src: it.favicon, alt: '', draggable: 'false' });
      img.addEventListener('error', () => wrap.replaceChildren(fb()));
      wrap.appendChild(img);
    } else wrap.appendChild(fb());
    return wrap;
  }

  function matches(it, words) {
    if (!words.length) return true;
    const hay = ((it.title || '') + ' ' + (it.url || '')).toLowerCase();
    return words.every((w) => hay.includes(w));
  }

  function paintList() {
    sw.listEl.replaceChildren(...(sw.shown.length ? sw.shown.map((it, i) => {
      const row = h('div', { class: 'sw' + (i === sw.sel ? ' sel' : ''), role: 'option' },
        favNode(it), h('span', { class: 'st' }, it.title || it.url || 'New tab'), h('span', { class: 'su' }, it.url || ''));
      row.addEventListener('pointerdown', (e) => e.preventDefault());
      row.addEventListener('click', () => activate(it));
      return row;
    }) : [h('div', { class: 'sw-empty' }, 'No matching tabs')]));
    C.pop.refresh();
    scrollSel();
  }

  function scrollSel() {
    const row = sw && sw.listEl.children[sw.sel];
    if (row && row.scrollIntoView) row.scrollIntoView({ block: 'nearest' });
  }

  function paintSel() {
    [...sw.listEl.children].forEach((r, i) => r.classList.toggle('sel', i === sw.sel));
    scrollSel();
  }

  function activate(it) {
    if (!it) return;
    post({ cmd: 'tab-activate', id: it.id });
    C.pop.close('switcher');
  }

  function filter() {
    const words = sw.input.value.toLowerCase().split(/\s+/).filter(Boolean);
    sw.shown = sw.all.filter((it) => matches(it, words));
    sw.sel = 0;
    paintList();
  }

  function openSwitcher(p) {
    const items = p.items || [];
    const listEl = h('div', { class: 'sw-list', role: 'listbox' });
    const state = { mode: p.mode, all: items, shown: items, sel: Math.max(0, Math.min(items.length - 1, p.index | 0)), listEl, input: null };
    const kids = [];
    if (p.mode === 'search') {
      const input = h('input', { type: 'text', placeholder: 'Search tabs', spellcheck: 'false', autocomplete: 'off', 'aria-label': 'Search tabs' });
      state.input = input;
      state.sel = 0;
      input.addEventListener('input', filter);
      input.addEventListener('keydown', (e) => {
        if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault();
          const n = sw.shown.length;
          if (n) { sw.sel = (sw.sel + (e.key === 'ArrowDown' ? 1 : -1) + n) % n; paintSel(); }
        } else if (e.key === 'Enter') { e.preventDefault(); activate(sw.shown[sw.sel]); }
        else if (e.key === 'Escape') { e.preventDefault(); C.pop.close('switcher'); }
      });
      kids.push(h('div', { class: 'sw-search' }, h('span', { html: icon('search') }), input));
    }
    kids.push(listEl);
    const el = h('div', { class: 'switcher' }, ...kids);
    sw = state;
    C.pop.show('switcher', el, { noEsc: p.mode === 'search', onClose: () => { if (sw === state) sw = null; } });
    paintList();
    if (state.input) setTimeout(() => state.input && state.input.focus(), 0);
  }

  /* ---- find ---- */
  let find = null; // {el, input, cnt}

  function sendFind(forward) {
    post({ cmd: 'find', text: find.input.value, forward, case: false });
  }

  function closeFind(notify) {
    if (!find) return;
    find = null;
    C.pop.close('find');
    if (notify) post({ cmd: 'find-close' });
  }

  function openFind() {
    if (find) { find.input.focus(); find.input.select(); return; }
    const input = h('input', { type: 'text', placeholder: 'Find in page', spellcheck: 'false', autocomplete: 'off', 'aria-label': 'Find in page' });
    const cnt = h('span', { class: 'cnt' });
    const mk = (ic, title, fn) => h('button', { class: 'ibtn', title, 'aria-label': title, html: icon(ic, 14), onclick: fn });
    const el = h('div', { class: 'find', role: 'search' }, input, cnt,
      mk('chevup', 'Previous (Shift+Enter)', () => { sendFind(false); input.focus(); }),
      mk('chevdown', 'Next (Enter)', () => { sendFind(true); input.focus(); }),
      h('span', { class: 'div' }),
      mk('close', 'Close', () => closeFind(true)));
    find = { el, input, cnt };
    input.addEventListener('input', () => { cnt.textContent = ''; sendFind(true); });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); sendFind(!e.shiftKey); }
      else if (e.key === 'Escape') { e.preventDefault(); closeFind(true); }
    });
    C.pop.show('find', el, { persistent: true, noEsc: true });
    setTimeout(() => { if (find) { find.input.focus(); find.input.select(); } }, 0);
  }

  C.switcher = {
    show: openSwitcher,
    move(i) {
      if (!sw) return;
      sw.sel = Math.max(0, Math.min(sw.shown.length - 1, i | 0));
      paintSel();
    },
    close() { C.pop.close('switcher'); },
  };
  C.find = {
    open: openFind,
    close: () => closeFind(false),
    result(p) {
      if (!find) return;
      const count = p && p.count | 0;
      if (!find.input.value) find.cnt.textContent = '';
      else if (!count) find.cnt.textContent = 'No results';
      else find.cnt.textContent = Math.max(1, (p.index | 0)) + '/' + count;
    },
  };
})();
