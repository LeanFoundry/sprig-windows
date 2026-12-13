/* Tab row: keyed rendering, drag to reorder, middle-click close, context menu. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h, icon, post } = U;

  const els = new Map(); // tab id -> {el, sig}
  const chips = new Map(); // key -> element
  let tabsEl, scroller;
  let lastActive = null;
  let drag = null;
  let pendingRender = false;
  let ghost = null; // landing place of a tab dragged from another window: {el, sig, x, pinned}
  let lastGhost = null; // {at, time}: where the landing place last was, as an index among the tabs

  function hostOf(url) {
    try { return new URL(url).hostname.replace(/^www\./, ''); } catch (e) { return ''; }
  }

  function faviconNode(t) {
    if (t.crashed) return h('span', { class: 'fav', html: icon('warning') });
    if (t.loading) return h('span', { class: 'fav' }, h('span', { class: 'spin' }));
    const fallback = () => {
      const url = t.display_url || t.url || '';
      const host = hostOf(url);
      if (!host || !t.display_url) return h('span', { class: 'glyph', html: icon('globe') });
      const ch = ((t.title || host).trim()[0] || host[0]).toUpperCase();
      return h('span', { class: 'letter', style: { background: 'hsl(' + U.hue(host) + ' 38% 46%)' } }, ch);
    };
    const wrap = h('span', { class: 'fav' });
    if (t.favicon) {
      const img = h('img', { src: t.favicon, alt: '', draggable: 'false' });
      img.addEventListener('error', () => { wrap.replaceChildren(fallback()); });
      wrap.appendChild(img);
    } else wrap.appendChild(fallback());
    return wrap;
  }

  function fill(el, t, gi) {
    el.className = 'tab' + (t.active ? ' active' : '') + (t.pinned ? ' pinned' : '') + (t.sleeping ? ' sleeping' : '') + (t.crashed ? ' crashed' : '') +
      (gi.mid ? ' gmid' : '') + (gi.notFirst ? ' gnotfirst' : '') + (t.split ? ' split' : '') + (gi.spl ? ' spl' : '') + (gi.spr ? ' spr' : '');
    el.setAttribute('aria-selected', t.active ? 'true' : 'false');
    // The active tab holds the address field, whose own text is the address.
    el.title = t.active ? '' : (t.crashed ? 'This tab crashed\n' : '') + (t.title || 'New tab') + (t.display_url ? '\n' + t.display_url : '');
    if (t.group) el.style.setProperty('--gc', 'hsl(' + U.hue(t.group) + ' 62% 52%)');
    else el.style.removeProperty('--gc');
    const tail = [
      t.audible ? h('span', { class: 'aud', html: icon('speaker', 14) }) : null,
      h('button', { class: 'x', tabindex: '-1', title: 'Close tab', 'aria-label': 'Close tab', html: icon('close', 12) }),
      t.group ? h('span', { class: 'gline' }) : null].filter(Boolean);
    const field = C.fieldEl;
    if (!t.active || !field) {
      el.replaceChildren(faviconNode(t), h('span', { class: 'title' }, t.title || (t.display_url ? t.display_url : 'New tab')), ...tail);
      return;
    }
    // The field is never taken out while it stays in this tab, so typing in it survives a title or
    // loading change; only the nodes around it are replaced.
    if (field.parentNode !== el) el.appendChild(field);
    for (const n of [...el.childNodes]) if (n !== field) n.remove();
    if (t.loading || t.crashed) el.insertBefore(faviconNode(t), field);
    el.append(...tail);
  }

  function render(S) {
    if (drag && drag.started) { pendingRender = true; return; }
    const tabs = S.tabs || [];
    const seen = new Set();
    const desired = [];
    let occ = {};
    tabs.forEach((t, i) => {
      seen.add(t.id);
      const prev = tabs[i - 1], next = tabs[i + 1];
      const gi = { mid: !!(t.group && next && next.group === t.group), notFirst: !!(t.group && prev && prev.group === t.group),
        spl: t.split === 'left' && !!next && next.split === 'right', spr: t.split === 'right' && !!prev && prev.split === 'left' };
      if (t.group && !gi.notFirst) {
        occ[t.group] = (occ[t.group] || 0) + 1;
        const key = t.group + '#' + occ[t.group];
        let chip = chips.get(key);
        if (!chip) { chip = h('span', { class: 'gchip' }); chips.set(key, chip); }
        chip.textContent = t.group;
        chip.title = t.group;
        chip.style.setProperty('--gc', 'hsl(' + U.hue(t.group) + ' 62% 52%)');
        chip.dataset.key = key;
        desired.push(chip);
      }
      const sig = JSON.stringify([t.title, t.display_url, t.favicon, t.loading, t.pinned, t.group, t.sleeping, t.audible, t.crashed, t.active, gi.mid, gi.notFirst, t.split, gi.spl, gi.spr]);
      let rec = els.get(t.id);
      if (!rec) { rec = { el: h('div', { role: 'tab', dataset: { id: t.id } }), sig: '' }; els.set(t.id, rec); }
      if (rec.sig !== sig) { rec.sig = sig; fill(rec.el, t, gi); }
      desired.push(rec.el);
    });
    for (const [id, rec] of els) if (!seen.has(id)) { rec.el.remove(); els.delete(id); }
    const used = new Set(desired);
    for (const [k, chip] of chips) if (!used.has(chip)) { chip.remove(); chips.delete(k); }
    let ref = tabsEl.firstChild;
    for (const node of desired) {
      if (node === ref) ref = ref.nextSibling;
      else tabsEl.insertBefore(node, ref);
    }
    if (S.active !== lastActive) { lastActive = S.active; revealActive(); }
    if (ghost) placeGhost();
    sizeRow(tabs);
    measure();
  }

  /* The tab list's width before it shrinks: full-width tabs, the active one as wide as an address
     bar. Chromium would otherwise size the scrolling list from the titles' text and leave the rest
     to the empty drag space. Counted from the tabs, never their titles, so a title change or hover
     cannot resize the tabs under the pointer. */
  function sizeRow(tabs) {
    let px = 0, active = 0;
    for (const t of tabs) {
      if (t.active) active = 1;
      else px += t.pinned ? 38 : 242;
    }
    if (ghost) px += ghost.pinned ? 38 : 242;
    for (const chip of chips.values()) px += chip.offsetWidth + 6;
    scroller.style.flexBasis = 'calc(' + (px + 10) + 'px' + (active ? ' + var(--active-now)' : '') + ')';
  }

  /* Narrow tabs drop their close button and title (class on #tabs, set from the measured width). */
  let measuring = false;
  function measure() {
    if (measuring) return;
    measuring = true;
    requestAnimationFrame(() => {
      measuring = false;
      const first = tabsEl.querySelector('.tab:not(.pinned):not(.active)');
      const w = first ? first.offsetWidth : 999;
      tabsEl.classList.toggle('narrow', w < 100);
      tabsEl.classList.toggle('tiny', w < 78);
    });
  }

  function revealActive() {
    const rec = els.get(lastActive);
    if (!rec) return;
    requestAnimationFrame(() => {
      const el = rec.el;
      const l = el.offsetLeft - 16, r = el.offsetLeft + el.offsetWidth + 16;
      if (l < scroller.scrollLeft) scroller.scrollLeft = l;
      else if (r > scroller.scrollLeft + scroller.clientWidth) scroller.scrollLeft = r - scroller.clientWidth;
    });
  }

  /* ---- landing place of a tab dragged from another window ---- */
  /* Puts the ghost tab between the tabs on either side of strip x `ghost.x` (CSS px, window
     coordinates). Positions of the tabs after it are taken as if it were not there, so it does
     not jump back and forth as it pushes them aside. */
  function placeGhost() {
    const x = ghost.x + scroller.scrollLeft - scroller.getBoundingClientRect().left;
    const gw = ghost.el.isConnected ? ghost.el.offsetWidth + 2 : 0;
    let after = false, before = null;
    for (const el of tabsEl.querySelectorAll('.tab')) {
      if (el === ghost.el) { after = true; continue; }
      const mid = el.offsetLeft - (after ? gw : 0) + el.offsetWidth / 2;
      if (mid > x) { before = el; break; }
    }
    if (ghost.el.nextSibling !== before || !ghost.el.isConnected) tabsEl.insertBefore(ghost.el, before);
    const all = [...tabsEl.querySelectorAll('.tab')];
    lastGhost = { at: all.indexOf(ghost.el), time: Date.now() };
  }

  function showGhost(p) {
    if (!p) {
      if (ghost) { ghost.el.remove(); ghost = null; sizeRow(C.S.tabs || []); }
      return;
    }
    if (!ghost) ghost = { el: h('div', { 'aria-hidden': 'true' }) };
    const sig = JSON.stringify([p.title, p.display_url, p.favicon, p.pinned]);
    if (ghost.sig !== sig) {
      ghost.sig = sig;
      fill(ghost.el, Object.assign({}, p, { active: false }), {});
      ghost.el.classList.add('ghost');
    }
    ghost.x = p.x;
    ghost.pinned = !!p.pinned;
    placeGhost();
    sizeRow(C.S.tabs || []);
  }

  /* ---- drag to reorder ---- */
  function tabEls() { return C.S.tabs.map((t) => els.get(t.id).el); }

  function startDrag() {
    const all = tabEls();
    drag.started = true;
    drag.all = all;
    drag.from = all.indexOf(drag.el);
    drag.left = drag.el.offsetLeft;
    drag.w = drag.el.offsetWidth + 2;
    drag.pinned = C.S.tabs.filter((t) => t.pinned).length;
    drag.isPinned = !!C.S.tabs[drag.from].pinned;
    drag.mids = all.map((e) => e.offsetLeft + e.offsetWidth / 2);
    drag.el.classList.add('dragging');
    // Captured only once the drag starts, so a plain click still reaches the site and star buttons.
    try { drag.el.setPointerCapture(drag.pointerId); } catch (err) { /* ignore */ }
    all.forEach((e) => { if (e !== drag.el) e.classList.add('shifting'); });
  }

  function dragTarget(dx) {
    const center = drag.left + drag.el.offsetWidth / 2 + dx;
    let to = 0;
    drag.mids.forEach((m, i) => { if (i !== drag.from && m < center) to++; });
    const lo = drag.isPinned ? 0 : drag.pinned;
    const hi = drag.isPinned ? Math.max(0, drag.pinned - 1) : drag.all.length - 1;
    return Math.max(lo, Math.min(hi, to));
  }

  /* A tab pulled this far above or below the row, or past either side of the window, leaves it:
     let go there and it moves to another window (or a new one). */
  const TEAR = 24;

  function isOut(e) {
    const r = tabsEl.getBoundingClientRect();
    return e.clientY < r.top - TEAR || e.clientY > r.bottom + TEAR || e.clientX < 0 || e.clientX > window.innerWidth;
  }

  function moveDrag(e) {
    const dx = e.clientX - drag.x0 + (scroller.scrollLeft - drag.scroll0);
    if (!drag.started) {
      if (Math.abs(dx) < 5 && Math.abs(e.clientY - drag.y0) < 5) return;
      startDrag();
    }
    const wasOut = drag.out;
    drag.out = isOut(e);
    drag.el.classList.toggle('detaching', drag.out);
    if (drag.out) {
      // Out of the row: the tab dims in its old place until it is let go, and the app is told
      // where the mouse is so another window's strip can show where the tab would land.
      drag.to = null;
      drag.all.forEach((e2) => { e2.style.transform = ''; });
      if (!drag.posting) {
        drag.posting = true;
        const id = drag.id;
        requestAnimationFrame(() => { if (drag && drag.id === id) { drag.posting = false; if (drag.out) post({ cmd: 'tab-drag', id }); } });
      }
      return;
    }
    if (wasOut) post({ cmd: 'tab-drag-end' });
    const to = dragTarget(dx);
    drag.to = to;
    const maxDx = tabsEl.scrollWidth - drag.left - drag.el.offsetWidth;
    drag.el.style.transform = 'translateX(' + Math.max(-drag.left, Math.min(maxDx, dx)) + 'px)';
    let k = 0;
    drag.all.forEach((e2, i) => {
      if (e2 === drag.el) return;
      const orig = i; // index in the original order
      const fin = k < to ? k : k + 1;
      k++;
      const shift = fin > orig ? drag.w : fin < orig ? -drag.w : 0;
      e2.style.transform = shift ? 'translateX(' + shift + 'px)' : '';
    });
  }

  function endDrag(commit) {
    const d = drag;
    drag = null;
    if (!d || !d.started) return;
    d.all.forEach((e) => { e.style.transform = ''; e.classList.remove('dragging', 'shifting', 'detaching'); });
    const idx = C.S.tabs.findIndex((t) => t.id === d.id);
    if (commit && d.out) {
      post({ cmd: 'tab-drop', id: d.id });
    } else if (d.out) {
      post({ cmd: 'tab-drag-end' });
    } else if (commit && idx >= 0 && d.to != null && d.to !== idx) {
      const tabs = C.S.tabs.slice();
      const [t] = tabs.splice(idx, 1);
      tabs.splice(d.to, 0, t);
      C.S.tabs = tabs;
      post({ cmd: 'tab-move', id: t.id, to: d.to });
    }
    pendingRender = false;
    C.renderAll();
  }

  /* ---- context menu ---- */
  function tabMenu(id, x, y) {
    const tabs = C.S.tabs;
    const i = tabs.findIndex((t) => t.id === id);
    if (i < 0) return;
    const t = tabs[i];
    const item = (label, action, disabled) => h('button', { class: 'mi', disabled: !!disabled, onclick: () => { C.pop.close('tabmenu'); post({ cmd: 'tab-menu', id, action }); } }, h('span', { class: 'grow' }, label));
    const el = h('div', { class: 'ctx', role: 'menu' },
      item('New tab to the right', 'new-right'),
      item('Reload', 'reload'),
      item('Duplicate', 'duplicate'),
      t.split ? item('Close split view', 'unsplit') : item('Split with next tab', 'split-next', tabs.length < 2),
      h('div', { class: 'sep' }),
      item(t.pinned ? 'Unpin tab' : 'Pin tab', t.pinned ? 'unpin' : 'pin'),
      item('Sleep tab', 'sleep', t.sleeping),
      h('div', { class: 'sep' }),
      item('Reopen closed tab', 'reopen', !C.S.can_reopen),
      item('Close tab', 'close'),
      item('Close other tabs', 'close-others', tabs.length < 2),
      item('Close tabs to the right', 'close-right', i === tabs.length - 1),
      h('div', { class: 'sep' }),
      item('Move to new window', 'move-window', tabs.length < 2));
    C.pop.show('tabmenu', el, { place: (n) => { n.style.left = x + 'px'; n.style.top = y + 'px'; } });
  }

  C.tabs = {
    render,
    ghost: showGhost,
    /* A tab that arrived from another window, dropped at strip x `p.x` (CSS px): it moves
       between the tabs it was dropped between. */
    place(p) {
      requestAnimationFrame(() => {
        const at = C.S.tabs.findIndex((t) => t.id === p.id);
        // The landing place the user saw: the arrived tab is active and wide, so the other tabs have
        // shrunk and the drop point now falls between different ones.
        if (lastGhost && Date.now() - lastGhost.time < 3000) {
          const to = lastGhost.at;
          lastGhost = null;
          if (at >= 0 && to !== at) post({ cmd: 'tab-move', id: p.id, to });
          return;
        }
        const others = C.S.tabs.filter((t) => t.id !== p.id);
        const x = p.x + scroller.scrollLeft - scroller.getBoundingClientRect().left;
        let to = 0;
        others.forEach((t) => { const r = els.get(t.id); if (r && r.el.offsetLeft + r.el.offsetWidth / 2 < x) to++; });
        if (at >= 0 && to !== at) post({ cmd: 'tab-move', id: p.id, to });
      });
    },
    init() {
      tabsEl = document.getElementById('tabs');
      scroller = document.getElementById('tabs-scroll');
      scroller.addEventListener('wheel', (e) => {
        if (e.deltaY && !e.deltaX) { scroller.scrollLeft += e.deltaY; e.preventDefault(); }
      }, { passive: false });

      tabsEl.addEventListener('pointerdown', (e) => {
        const el = e.target.closest('.tab');
        if (!el) return;
        if (e.button === 1) { e.preventDefault(); return; }
        if (e.button !== 0 || e.target.closest('.x') || e.target.closest('#addr')) return;
        const id = +el.dataset.id;
        if (id !== C.S.active) post({ cmd: 'tab-activate', id });
        drag = { id, el, pointerId: e.pointerId, x0: e.clientX, y0: e.clientY, scroll0: scroller.scrollLeft, started: false, to: null, out: false };
      });
      // On the window: until a drag starts the pointer is not captured, and a quick pull can
      // leave the row before the first move is seen.
      window.addEventListener('pointermove', (e) => { if (drag) moveDrag(e); });
      window.addEventListener('pointerup', (e) => { if (drag && e.button === 0) endDrag(true); });
      tabsEl.addEventListener('pointercancel', () => endDrag(false));
      tabsEl.addEventListener('lostpointercapture', () => { if (drag) endDrag(false); });

      tabsEl.addEventListener('click', (e) => {
        const x = e.target.closest('.x');
        if (!x) return;
        const el = x.closest('.tab');
        post({ cmd: 'tab-close', id: +el.dataset.id });
      });
      tabsEl.addEventListener('auxclick', (e) => {
        if (e.button !== 1) return;
        const el = e.target.closest('.tab');
        if (el) { e.preventDefault(); post({ cmd: 'tab-close', id: +el.dataset.id }); }
      });
      tabsEl.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        const el = e.target.closest('.tab');
        if (el && !e.target.closest('#field')) tabMenu(+el.dataset.id, e.clientX, e.clientY);
      });
      window.addEventListener('resize', measure);
      document.getElementById('newtab').addEventListener('click', () => post({ cmd: 'tab-new' }));
    },
  };
})();
