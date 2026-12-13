/* History page: visited pages latest first, grouped by day, with search, select and delete.
   Rust answers `history-list` with window.sprig.history and `history-remove` with historyRemoved. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const { h, post, icon } = U;

  const S = { query: '', entries: [], total: 0, selected: new Set(), loading: false };
  let find, bar, list, timer;

  const dayKey = (secs) => new Date(secs * 1000).toDateString();
  function dayLabel(secs) {
    const d = new Date(secs * 1000);
    const today = new Date();
    const yesterday = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
    if (d.toDateString() === today.toDateString()) return 'Today';
    if (d.toDateString() === yesterday.toDateString()) return 'Yesterday';
    return d.toLocaleDateString(undefined, { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' });
  }
  const time = (secs) => new Date(secs * 1000).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  function host(url) {
    try { return new URL(url).hostname.replace(/^www\./, ''); } catch (e) { return url; }
  }

  function request(offset) {
    S.loading = true;
    post({ cmd: 'history-list', query: S.query, offset });
  }

  function remove(urls) {
    if (urls.length) post({ cmd: 'history-remove', urls });
  }

  function row(e) {
    const name = host(e.url);
    const box = h('input', { type: 'checkbox', 'aria-label': 'Select ' + (e.title || e.url), checked: S.selected.has(e.url) });
    const r = h('div', { class: 'hrow' + (S.selected.has(e.url) ? ' sel' : '') },
      box,
      h('span', { class: 'time' }, time(e.last_visit)),
      h('span', { class: 'av', style: { background: 'hsl(' + U.hue(name) + ' 45% 48%)' } }, (name[0] || '?').toUpperCase()),
      h('a', { href: e.url, title: e.url }, h('span', { class: 't' }, e.title || e.url), h('span', { class: 'u' }, name)),
      h('button', { class: 'ibtn', title: 'Remove from history', 'aria-label': 'Remove ' + (e.title || e.url) + ' from history', html: icon('close', 14), onclick: () => remove([e.url]) }));
    box.addEventListener('change', () => {
      if (box.checked) S.selected.add(e.url);
      else S.selected.delete(e.url);
      r.classList.toggle('sel', box.checked);
      renderBar();
    });
    return r;
  }

  function renderBar() {
    const n = S.selected.size;
    if (!n) {
      bar.replaceChildren(h('span', null, S.total ? S.total + (S.total === 1 ? ' page' : ' pages') : ''));
      return;
    }
    bar.replaceChildren(
      h('span', null, n + ' selected'),
      h('button', { class: 'btn small', onclick: () => { S.selected.clear(); render(); } }, 'Cancel'),
      h('button', { class: 'btn small danger', onclick: () => remove([...S.selected]) }, 'Delete'));
  }

  function render() {
    renderBar();
    if (!S.entries.length) {
      list.replaceChildren(h('div', { class: 'empty' }, S.loading ? '' : S.query ? 'No pages match "' + S.query + '"' : 'No history yet'));
      return;
    }
    const out = [];
    let key = null;
    let card = null;
    for (const e of S.entries) {
      const k = dayKey(e.last_visit);
      if (k !== key) {
        key = k;
        out.push(h('div', { class: 'day' }, dayLabel(e.last_visit)));
        card = h('div', { class: 'card' });
        out.push(card);
      }
      card.appendChild(row(e));
    }
    if (S.entries.length < S.total) {
      const more = h('button', { id: 'more', class: 'btn' }, 'Show more');
      more.addEventListener('click', () => { more.disabled = true; request(S.entries.length); });
      out.push(more);
    }
    list.replaceChildren(...out);
  }

  function boot() {
    find = h('input', { id: 'find', type: 'search', placeholder: 'Search history', 'aria-label': 'Search history', autocomplete: 'off', spellcheck: 'false' });
    find.addEventListener('input', () => {
      clearTimeout(timer);
      timer = setTimeout(() => { S.query = find.value.trim(); S.selected.clear(); request(0); }, 120);
    });
    bar = h('div', { id: 'bar' });
    list = h('div', { id: 'list' });
    document.body.appendChild(h('div', { id: 'wrap' }, h('div', { id: 'head' }, h('h1', null, 'History'), find, bar), list));
    document.addEventListener('keydown', (ev) => {
      if ((ev.ctrlKey && ev.key.toLowerCase() === 'f') || (ev.key === '/' && document.activeElement !== find)) { ev.preventDefault(); find.focus(); find.select(); }
      if (ev.key === 'Delete' && S.selected.size && document.activeElement !== find) remove([...S.selected]);
    });

    U.define({
      history(p) {
        // A later page must continue exactly where the list ends; a repeated or stale reply is dropped.
        if (!p || p.query !== S.query || (p.offset && p.offset !== S.entries.length)) return;
        S.loading = false;
        S.entries = p.offset ? S.entries.concat(p.entries) : p.entries;
        S.total = p.total;
        render();
      },
      historyRemoved(urls) {
        for (const u of urls || []) S.selected.delete(u);
        request(0);
      },
    });
    find.focus();
    render();
    request(0);
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
