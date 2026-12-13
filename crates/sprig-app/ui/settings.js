/* Settings core: state, save protocol, row builder, section nav, filter box.
   Sections register themselves with St.addSection (settings-sections.js, -apps.js, -keys.js, -ext.js). */
(function () {
  'use strict';
  const U = window.SprigUI;
  const { h, post } = U;

  const St = (U.settings = {
    data: { settings: {}, spaces: [], extensions: [], apps: [], commands: [], version: '', webview_version: '', data_dir: '' },
    sections: [],
    section: 'general',
    query: '',
    pending: {}, // key -> value before the unsaved change
    errors: {},
    notes: {},
    deferred: false,
  });

  const ORDER = ['general', 'apps', 'appearance', 'tabs', 'browsing', 'spaces', 'profiles', 'privacy', 'sites', 'extensions', 'keyboard', 'about'];
  St.addSection = (s) => { St.sections.push(s); St.sections.sort((a, b) => ORDER.indexOf(a.id) - ORDER.indexOf(b.id)); };
  St.cfg = (k) => St.data.settings[k];

  /* ---- saving ---- */
  St.set = function (key, value) {
    if (!(key in St.pending)) St.pending[key] = St.data.settings[key];
    St.data.settings[key] = value;
    delete St.errors[key];
    delete St.notes[key];
    paintStatus(key);
    post({ cmd: 'set', key, value });
  };

  function paintStatus(key) {
    document.querySelectorAll('.status[data-key="' + key + '"]').forEach((el) => {
      const err = St.errors[key];
      el.textContent = err || (St.notes[key] ? 'Saved' : '');
      el.className = 'status' + (err ? ' err' : St.notes[key] ? ' ok' : '');
    });
  }

  St.saved = function (p) {
    if (!p || !p.key) return;
    if (p.ok) {
      delete St.pending[p.key];
      delete St.errors[p.key];
      St.notes[p.key] = true;
      paintStatus(p.key);
      setTimeout(() => { delete St.notes[p.key]; paintStatus(p.key); }, 1600);
    } else {
      if (p.key in St.pending) { St.data.settings[p.key] = St.pending[p.key]; delete St.pending[p.key]; }
      if (St.onRevert && St.onRevert[p.key]) St.onRevert[p.key]();
      St.errors[p.key] = p.error || 'Could not save this setting.';
      St.render(true);
    }
  };

  /* ---- controls ---- */
  St.switchCtl = function (key, label) {
    const on = () => !!St.cfg(key);
    const b = h('button', { class: 'switch', role: 'switch', 'aria-checked': String(on()), 'aria-label': label });
    b.addEventListener('click', () => { St.set(key, !on()); b.setAttribute('aria-checked', String(on())); });
    return b;
  };

  St.segCtl = function (key, opts) {
    const wrap = h('div', { class: 'seg', role: 'group' });
    const paint = () => [...wrap.children].forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.v === String(St.cfg(key)))));
    opts.forEach(([v, label]) => wrap.appendChild(h('button', { dataset: { v }, onclick: () => { St.set(key, v); paint(); } }, label)));
    paint();
    return wrap;
  };

  St.selectCtl = function (key, opts, label) {
    const cur = St.cfg(key);
    const list = opts.slice();
    if (!list.some(([v]) => String(v) === String(cur))) list.push([cur, String(cur)]);
    const sel = h('select', { class: 'select', 'aria-label': label }, list.map(([v, l]) => h('option', { value: String(v) }, l)));
    sel.value = String(cur);
    sel.addEventListener('change', () => St.set(key, typeof opts[0][0] === 'number' ? Number(sel.value) : sel.value));
    return sel;
  };

  /* Text input committed on Enter or blur. validate(value) -> error string or ''. */
  St.textCtl = function (key, o) {
    o = o || {};
    const input = h('input', { class: 'input' + (o.mono ? ' mono' : '') + ' grow', type: 'text', value: St.cfg(key) || '', placeholder: o.placeholder || '', spellcheck: 'false', 'aria-label': o.label });
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') input.blur();
      else if (e.key === 'Escape') { input.value = St.cfg(key) || ''; input.classList.remove('invalid'); input.blur(); }
    });
    input.addEventListener('change', () => {
      const v = input.value.trim();
      const bad = o.validate ? o.validate(v) : '';
      if (bad) { St.errors[key] = bad; input.classList.add('invalid'); paintStatus(key); return; }
      input.classList.remove('invalid');
      input.value = v;
      if (v !== St.cfg(key)) St.set(key, v);
      else { delete St.errors[key]; paintStatus(key); }
    });
    return input;
  };

  /* ---- rows ---- */
  /* row: {label, desc, kw, key, ctl: () => Node|Node[], block, custom: () => Node[]} */
  St.build = function (r) {
    const status = r.key ? h('div', { class: 'status', dataset: { key: r.key } }) : null;
    let el;
    if (r.custom) {
      el = h('div', { class: 'row' + (r.block ? ' block' : '') }, r.custom());
      // A custom row may place its own status; otherwise errors for its key go under it.
      if (status && !el.querySelector('.status')) el.appendChild(status);
    }
    else {
      el = h('div', { class: 'row' + (r.block ? ' block' : '') },
        h('div', { class: 'text' }, h('div', { class: 'label' }, r.label, r.mark ? h('span', { class: 'changed', title: 'Changed from default' }) : null), r.desc ? h('div', { class: 'desc' }, r.desc) : null, r.block ? null : status),
        r.ctl ? h('div', { class: 'ctl' }, r.ctl()) : null);
      if (r.block && status) el.appendChild(status);
    }
    if (status) { const k = r.key; queueMicrotask(() => paintStatus(k)); }
    return el;
  };

  const matches = (r, words) => {
    const hay = ((r.label || '') + ' ' + (r.desc || '') + ' ' + (r.kw || '')).toLowerCase();
    return words.every((w) => hay.includes(w));
  };

  function cardsFor(rows, filterWords) {
    const out = [];
    let card = null;
    const flush = () => { card = null; };
    for (const r of rows) {
      if (r.heading != null) { if (filterWords) continue; flush(); out.push(h('h3', null, r.heading)); continue; }
      if (r.free) { if (filterWords) continue; flush(); out.push(r.free()); continue; }
      if (filterWords && !matches(r, filterWords)) continue;
      if (!card) { card = h('div', { class: 'card' }); out.push(card); }
      card.appendChild(St.build(r));
    }
    return out;
  }

  St.render = function (force) {
    const pane = document.getElementById('pane');
    const a = document.activeElement;
    if (!force && pane.contains(a) && /^(INPUT|SELECT|TEXTAREA)$/.test(a.tagName)) { St.deferred = true; return; }
    St.deferred = false;
    const words = St.query.toLowerCase().split(/\s+/).filter(Boolean);
    const kids = [];
    if (words.length) {
      for (const s of St.sections) {
        const cards = cardsFor(s.rows(), words);
        if (cards.length) kids.push(h('h2', null, s.label), ...cards);
      }
      if (!kids.length) kids.push(h('div', { class: 'empty' }, 'No settings match \u201c' + St.query.trim() + '\u201d.'));
    } else {
      const s = St.sections.find((x) => x.id === St.section) || St.sections[0];
      kids.push(h('h2', null, s.label), ...cardsFor(s.rows(), null));
    }
    pane.replaceChildren(...kids);
    document.querySelectorAll('#nav button').forEach((b) => b.setAttribute('aria-current', String(!words.length && b.dataset.id === St.section)));
  };

  St.select = function (id) {
    if (!St.sections.some((s) => s.id === id)) return;
    St.section = id;
    St.query = '';
    const f = document.getElementById('find');
    if (f) f.value = '';
    if (location.hash !== '#' + id) history.replaceState(null, '', '#' + id);
    St.render(true);
    document.getElementById('main').scrollTop = 0;
  };

  St.rerenderSoon = () => St.render(false);
})();
