/* Nav buttons, the address field (inside the active tab) with suggestions, extension icons. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h, icon, post } = U;

  let input, field, fieldIcon, fieldTitle, extsEl;
  let dirty = false;
  let seq = 0;
  let items = [];
  let sel = -1;
  let wasUnfocused = false;
  let lastSig = {};

  const KIND_ICON = { history: 'clock', bookmark: 'star', tab: 'tab', search: 'search', site: 'globe', url: 'arrow' };

  function same(key, val) {
    const j = JSON.stringify(val);
    if (lastSig[key] === j) return true;
    lastSig[key] = j;
    return false;
  }

  /* ---- field text ---- */
  function syncText(S) {
    const want = S.display_url || '';
    const focused = document.activeElement === input;
    if (focused && dirty) return;
    const key = String(S.active) + '|' + want;
    if (lastSig.text === key && input.value === want) return;
    lastSig.text = key;
    if (input.value !== want) input.value = want;
  }

  /* The page title, shown in place of the address until the field is clicked or focused. */
  function renderTitle(S) {
    const t = (S.tabs || []).find((x) => x.id === S.active);
    const text = (t && t.title) || S.display_url || 'New tab';
    if (fieldTitle.textContent !== text) fieldTitle.textContent = text;
  }

  function renderField(S) {
    const perm = S.prompt && S.prompt.kind !== 'download';
    const key = [perm ? S.prompt.id : 0, !!S.secure, !!S.display_url].join('|');
    if (lastSig.ficon === key) return;
    lastSig.ficon = key;
    fieldIcon.className = 'field-icon';
    if (perm) {
      fieldIcon.classList.add('perm');
      fieldIcon.innerHTML = icon(S.prompt.kind === 'camera' ? 'camera' : S.prompt.kind === 'microphone' ? 'mic' : 'bell');
      fieldIcon.title = 'A site is asking for permission';
      fieldIcon.tabIndex = 0;
    } else {
      fieldIcon.tabIndex = -1;
      if (S.secure) { fieldIcon.classList.add('secure'); fieldIcon.innerHTML = icon('lock'); fieldIcon.title = 'Connection is secure'; }
      else if (S.display_url) { fieldIcon.innerHTML = icon('globe'); fieldIcon.title = 'Connection is not secure'; }
      else { fieldIcon.innerHTML = icon('search'); fieldIcon.title = ''; }
    }
  }

  /* The star: hollow on a web page, filled on a bookmarked one, gone elsewhere. */
  function renderStar(S) {
    const star = field.querySelector('#star');
    const b = S.bookmarked;
    const key = String(b);
    if (lastSig.star === key) return;
    lastSig.star = key;
    star.hidden = b == null;
    star.classList.toggle('on', b === true);
    star.innerHTML = icon(b ? 'star-fill' : 'star');
    star.title = b ? 'Remove bookmark (Ctrl+D)' : 'Bookmark this page (Ctrl+D)';
    star.ariaLabel = star.title;
    star.setAttribute('aria-pressed', b ? 'true' : 'false');
  }

  function renderNav(S) {
    const back = document.getElementById('back');
    const fwd = document.getElementById('forward');
    const rel = document.getElementById('reload');
    back.disabled = !S.back;
    fwd.disabled = !S.forward;
    const key = S.loading ? 'stop' : 'reload';
    if (rel.dataset.mode !== key) {
      rel.dataset.mode = key;
      rel.innerHTML = icon(S.loading ? 'stop' : 'reload');
      rel.title = rel.ariaLabel = S.loading ? 'Stop' : 'Reload';
    }
  }

  function renderExts(S) {
    const list = (S.extensions || []).filter((x) => x.pinned);
    if (same('exts', list)) return;
    extsEl.replaceChildren(...list.map((x) => {
      const btn = h('button', { class: 'ext' + (x.open ? ' on' : ''), title: x.name, 'aria-label': x.name, 'aria-pressed': x.side_panel ? String(!!x.open) : null, tabindex: '-1' });
      if (x.icon) {
        const img = h('img', { src: x.icon, alt: '', draggable: 'false' });
        img.addEventListener('error', () => btn.replaceChildren(letter(x)));
        btn.appendChild(img);
      } else btn.appendChild(letter(x));
      btn.addEventListener('click', () => {
        const r = btn.getBoundingClientRect();
        post({ cmd: 'ext-click', id: x.id, left: Math.round(r.left), right: Math.round(r.right), bottom: Math.round(r.bottom) });
      });
      return btn;
    }));
  }
  /* The icon of extension `x`, or its first letter when it has none. Also used by the Extensions panel. */
  C.extIcon = function (x) {
    if (!x.icon) return letter(x);
    const img = h('img', { src: x.icon, alt: '', draggable: 'false' });
    img.addEventListener('error', () => img.replaceWith(letter(x)));
    return img;
  };
  function letter(x) {
    return h('span', { class: 'letter', style: { background: 'hsl(' + U.hue(x.name || x.id || '?') + ' 40% 46%)' } }, ((x.name || '?').trim()[0] || '?').toUpperCase());
  }

  /* ---- suggestions ---- */
  function closeSuggest() {
    items = [];
    sel = -1;
    C.pop.close('suggest');
  }

  function paintSel() {
    const p = C.pop.get('suggest');
    if (!p) return;
    [...p.el.children].forEach((row, i) => row.classList.toggle('sel', i === sel));
  }

  function showSuggest() {
    if (!items.length || document.activeElement !== input) { closeSuggest(); return; }
    const rows = items.map((it, i) => {
      const row = h('div', { class: 'sg' + (i === sel ? ' sel' : ''), role: 'option' },
        h('span', { class: 'sico', html: icon(KIND_ICON[it.kind] || 'search', 16) }));
      if (it.kind === 'search') {
        row.appendChild(h('span', { class: 'stitle' }, it.title || it.url));
      } else {
        row.appendChild(h('span', { class: 'stitle' }, it.title || it.url));
        if (it.title && it.url) row.appendChild(h('span', { class: 'surl' }, '\u2014 ' + it.url));
      }
      if (it.kind === 'tab') row.appendChild(h('span', { class: 'badge' }, 'Switch to tab'));
      row.addEventListener('pointerdown', (e) => e.preventDefault());
      row.addEventListener('pointermove', () => { if (sel !== i) { sel = i; paintSel(); } });
      row.addEventListener('click', () => choose(it));
      return row;
    });
    const existing = C.pop.get('suggest');
    if (existing) { existing.el.replaceChildren(...rows); C.pop.refresh(); return; }
    const el = h('div', { class: 'suggest', role: 'listbox' }, ...rows);
    C.pop.show('suggest', el, {
      noEsc: true,
      keep: (t) => field.contains(t),
      place: (n) => {
        // At least as wide as a full address bar, even when the active tab is narrow.
        const r = field.getBoundingClientRect();
        const w = Math.min(Math.max(r.width, 480), window.innerWidth - 16);
        n.style.left = Math.max(8, Math.min(r.left, window.innerWidth - w - 8)) + 'px';
        n.style.top = r.bottom + 4 + 'px';
        n.style.width = w + 'px';
      },
    });
  }

  function choose(it) {
    if (it.kind === 'tab') post({ cmd: 'switch-url', url: it.url });
    else post({ cmd: 'nav', url: it.url });
    finish();
  }

  function finish() {
    dirty = false;
    closeSuggest();
    input.blur();
  }

  function revert() {
    dirty = false;
    lastSig.text = null;
    input.value = C.S.display_url || '';
  }

  function onKey(e) {
    const open = items.length && C.pop.has('suggest');
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!items.length) return;
      e.preventDefault();
      if (!open) { showSuggest(); return; }
      const n = items.length;
      sel = e.key === 'ArrowDown' ? (sel + 1 >= n ? -1 : sel + 1) : (sel < 0 ? n - 1 : sel - 1);
      paintSel();
    } else if (e.key === 'Tab' && !e.shiftKey && open) {
      e.preventDefault();
      const it = items[sel >= 0 ? sel : 0];
      input.value = it.kind === 'search' ? (it.title || it.url) : it.url;
      onInput();
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (open && sel >= 0) choose(items[sel]);
      else { post({ cmd: 'nav', url: input.value }); finish(); }
    } else if (e.key === 'Escape') {
      e.preventDefault();
      closeSuggest();
      if (dirty) { revert(); input.select(); } else input.blur();
    }
  }

  function onInput() {
    dirty = true;
    seq++;
    post({ cmd: 'suggest', seq, q: input.value });
  }

  C.address = {
    render(S) {
      renderNav(S);
      renderField(S);
      renderTitle(S);
      renderStar(S);
      syncText(S);
      renderExts(S);
    },
    suggestions(p) {
      if (!p || p.seq < seq) return;
      if (document.activeElement !== input) return;
      items = (p.items || []).slice(0, 8);
      sel = -1;
      showSuggest();
    },
    focus() { input.focus(); input.select(); },
    blur() { input.blur(); },
    init() {
      field = C.fieldEl;
      input = field.querySelector('#addr');
      fieldIcon = field.querySelector('#field-icon');
      fieldTitle = field.querySelector('#field-title');
      // Editing shows the address; otherwise the title. Focus from code (Ctrl+L) edits too.
      input.addEventListener('focus', () => field.classList.add('editing'));
      input.addEventListener('blur', () => field.classList.remove('editing'));
      fieldTitle.addEventListener('click', () => input.focus());
      extsEl = document.getElementById('exts');

      input.addEventListener('mousedown', () => { wasUnfocused = document.activeElement !== input; });
      input.addEventListener('mouseup', (e) => { if (wasUnfocused) e.preventDefault(); wasUnfocused = false; });
      input.addEventListener('focus', () => input.select());
      input.addEventListener('input', onInput);
      input.addEventListener('keydown', onKey);
      input.addEventListener('blur', () => {
        closeSuggest();
        revert();
        // When the page takes the keyboard the field stays the strip's focused element. A click on
        // another tab would then reopen it first, and the widened active tab would take that click.
        if (document.activeElement === input) input.blur();
      });
      // clicking the field's padding focuses the input
      field.addEventListener('mousedown', (e) => { if (e.target === field) { e.preventDefault(); input.focus(); } });

      document.getElementById('back').addEventListener('click', () => post({ cmd: 'back' }));
      document.getElementById('forward').addEventListener('click', () => post({ cmd: 'forward' }));
      document.getElementById('reload').addEventListener('click', (e) => post({ cmd: e.currentTarget.dataset.mode === 'stop' ? 'stop' : 'reload' }));
      fieldIcon.addEventListener('click', () => {
        if (fieldIcon.classList.contains('perm')) C.panels.showPrompt(true);
        else if (C.pop.has('site')) C.pop.close('site');
        else C.panels.openSite();
      });
      field.querySelector('#star').addEventListener('click', () => {
        if (C.S.bookmarked != null) post({ cmd: 'bookmark', on: !C.S.bookmarked });
      });
    },
  };
})();
