/* Menu, downloads panel and button, permission card, spaces chip, install-as-app dialog. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const C = (U.chrome = U.chrome || {});
  const { h, icon, post } = U;

  let menuBtn, dlBtn, chip;
  let dismissedPrompt = null;
  let dlStruct = '';
  let lastSig = {};

  const stripH = () => document.getElementById('strip').offsetHeight;
  const below = () => stripH() + 2;

  /* ---- three-dot menu ---- */
  function menuAction(action, stay) {
    post({ cmd: 'menu', action });
    if (!stay) C.pop.close('menu');
  }

  function openMenu() {
    const S = C.S;
    const item = (label, fn, o) => h('button', { class: 'mi', role: 'menuitem', onclick: fn, disabled: o && o.disabled }, h('span', { class: 'grow' }, label), o && o.hint ? h('span', { class: 'hint' }, o.hint) : null);
    const act = (label, action) => item(label, () => menuAction(action));
    const spaces = S.spaces || [];
    const P = S.page || {};
    const tool = (label, action, off) => { const b = item(label, () => menuAction(action), { disabled: off }); b.dataset.action = action; return b; };
    const el = h('div', { class: 'menu', role: 'menu' },
      item('New tab', () => { C.pop.close('menu'); post({ cmd: 'tab-new' }); }),
      act('New window', 'new-window'),
      item('Downloads', () => { menuAction('downloads'); openDownloads(); }),
      act('Find in page', 'find'),
      h('div', { class: 'sep' }),
      h('div', { class: 'zoomrow' },
        h('span', { class: 'lbl' }, 'Zoom'),
        h('button', { class: 'ibtn', title: 'Zoom out', 'aria-label': 'Zoom out', html: icon('minus', 14), onclick: () => menuAction('zoom-out', true) }),
        h('span', { class: 'val', id: 'zoom-val' }, (S.zoom || 100) + '%'),
        h('button', { class: 'ibtn', title: 'Zoom in', 'aria-label': 'Zoom in', html: icon('plus', 14), onclick: () => menuAction('zoom-in', true) }),
        h('button', { class: 'rst', onclick: () => menuAction('zoom-reset', true) }, 'Reset')),
      act('Print', 'print'),
      h('div', { class: 'sep' }),
      tool('Reader view', 'reader', !P.reader),
      tool(P.dusk ? 'Turn off dark page' : 'Dark page on this site', 'dark-page', !P.web),
      tool('Hide an element\u2026', 'hide-element', !P.web),
      item('Install as app\u2026', () => { C.pop.close('menu'); post({ cmd: 'app-install-start' }); }),
      spaces.length > 1 ? [h('div', { class: 'sep' }), h('div', { class: 'pop-label' }, 'Spaces'),
        spaces.map((sp, i) => h('button', { class: 'mi', role: 'menuitem', onclick: () => menuAction('space:' + i) },
          h('span', { class: 'tick', html: i === S.space_index ? icon('check', 14) : '' }), h('span', { class: 'grow' }, sp.name)))] : null,
      h('div', { class: 'sep' }),
      (S.profiles || []).length > 1 ? [h('div', { class: 'pop-label' }, 'Profiles'),
        S.profiles.map((name) => h('button', { class: 'mi', role: 'menuitem', onclick: () => menuAction('profile:' + name) },
          h('span', { class: 'tick', html: name === S.profile ? icon('check', 14) : '' }), h('span', { class: 'grow' }, name)))] : null,
      act((S.profiles || []).length > 1 ? 'Manage profiles' : 'Profiles', 'profiles'),
      act('History', 'history'),
      act('Extensions', 'extensions'),
      act('Settings', 'settings'),
      act('Quit', 'quit'));
    C.pop.show('menu', el, { keep: (t) => menuBtn.contains(t), place: (n) => { n.style.right = '8px'; n.style.top = below() + 'px'; } });
  }

  /* ---- downloads ---- */
  function fmt(n) {
    if (!(n >= 0)) return '';
    const u = ['B', 'KB', 'MB', 'GB', 'TB'];
    let i = 0;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return (i === 0 ? Math.round(n) : n.toFixed(n >= 100 ? 0 : 1)) + ' ' + u[i];
  }
  function dlMeta(d) {
    if (d.state === 'done') return 'Done' + (d.total > 0 ? ', ' + fmt(d.total) : d.received > 0 ? ', ' + fmt(d.received) : '');
    if (d.state === 'failed') return 'Failed';
    return d.total > 0 ? fmt(d.received) + ' of ' + fmt(d.total) : fmt(d.received);
  }
  const dlAct = (id, action) => () => post({ cmd: 'download', id, action });

  function dlRow(d) {
    const btn = (label, action, cls) => h('button', { class: 'btn small' + (cls ? ' ' + cls : ''), onclick: dlAct(d.id, action) }, label);
    const bar = h('div', { class: 'bar' + (d.total > 0 ? '' : ' indet') }, h('i', { style: { width: d.total > 0 ? Math.min(100, (d.received / d.total) * 100) + '%' : '' } }));
    return h('div', { class: 'dl', dataset: { id: d.id } },
      h('div', { class: 'name', title: d.filename }, d.filename),
      h('div', { class: 'meta' + (d.state === 'failed' ? ' failed' : '') }, dlMeta(d)),
      d.state === 'progress' ? bar : null,
      h('div', { class: 'row' },
        d.state === 'progress' ? btn('Cancel', 'cancel') : null,
        d.state === 'done' ? [btn('Open', 'open'), btn('Show in folder', 'show')] : null,
        d.state !== 'progress' ? btn('Remove from list', 'remove') : null));
  }

  function renderDownloadsPanel() {
    const p = C.pop.get('downloads');
    if (!p) return;
    const list = C.S.downloads || [];
    const struct = JSON.stringify(list.map((d) => [d.id, d.filename, d.state, d.total > 0]));
    if (struct !== dlStruct) {
      dlStruct = struct;
      p.el.replaceChildren(...(list.length ? list.map(dlRow) : [h('div', { class: 'empty' }, 'No downloads')]));
      C.pop.refresh();
      return;
    }
    list.forEach((d) => {
      const row = p.el.querySelector('.dl[data-id="' + d.id + '"]');
      if (!row) return;
      row.querySelector('.meta').textContent = dlMeta(d);
      const i = row.querySelector('.bar i');
      if (i && d.total > 0) i.style.width = Math.min(100, (d.received / d.total) * 100) + '%';
    });
  }

  function openDownloads() {
    dlStruct = '';
    const el = h('div', { class: 'dls' });
    C.pop.show('downloads', el, {
      keep: (t) => dlBtn.contains(t),
      place: (n) => {
        const a = dlBtn.hidden ? menuBtn : dlBtn;
        n.style.right = Math.max(4, window.innerWidth - a.getBoundingClientRect().right) + 'px';
        n.style.top = below() + 'px';
      },
    });
    renderDownloadsPanel();
  }

  function renderDlButton(S) {
    const list = S.downloads || [];
    dlBtn.hidden = !list.length;
    const prog = list.filter((d) => d.state === 'progress');
    const sig = prog.length ? 'p' + (prog.every((d) => d.total > 0) ? Math.round((prog.reduce((a, d) => a + d.received, 0) / Math.max(1, prog.reduce((a, d) => a + d.total, 0))) * 100) : 'i') : 'n';
    if (lastSig.dl !== sig) {
      lastSig.dl = sig;
      let ring = '';
      if (prog.length) {
        const C2 = 2 * Math.PI * 11;
        const frac = sig === 'pi' ? 0.25 : parseInt(sig.slice(1), 10) / 100;
        ring = '<svg class="ring' + (sig === 'pi' ? ' indet' : '') + '" viewBox="0 0 26 26"><circle class="bg" cx="13" cy="13" r="11"/><circle class="fg" cx="13" cy="13" r="11" stroke-dasharray="' + C2.toFixed(2) + '" stroke-dashoffset="' + (C2 * (1 - frac)).toFixed(2) + '"/></svg>';
      }
      dlBtn.innerHTML = ring + icon('download', 14);
    }
    renderDownloadsPanel();
  }

  /* ---- permission card ---- */
  const PHRASE = {
    location: 'wants to know your location',
    notifications: 'wants to send notifications',
    'automatic downloads': 'wants to download several files',
    'file editing': 'wants to save changes to your files',
    autoplay: 'wants to play media on its own',
    fonts: 'wants to use the fonts on this computer',
    'midi devices': 'wants full control of your MIDI devices',
    'window management': 'wants to place windows across your screens',
    'storage and other': 'wants to keep its data on this device, or use another feature Sprig cannot name',
  };

  function showPrompt(force) {
    const pr = C.S.prompt;
    if (!pr || pr.kind === 'download') return;
    const answer = (allow) => { post({ cmd: 'permission', id: pr.id, allow }); C.pop.close('prompt'); };
    const el = h('div', { class: 'prompt', role: 'dialog', dataset: { id: pr.id } },
      h('div', { class: 'q' }, h('b', null, pr.origin), ' ' + (PHRASE[pr.kind] || 'wants to use your ' + pr.kind)),
      h('div', { class: 'row' },
        h('button', { class: 'btn', onclick: () => answer(false) }, 'Block'),
        h('button', { class: 'btn primary', onclick: () => answer(true) }, 'Allow')));
    C.pop.show('prompt', el, {
      onClose: () => { dismissedPrompt = pr.id; },
      place: (n) => {
        const r = document.getElementById('field').getBoundingClientRect();
        n.style.left = r.left + 'px';
        n.style.top = r.bottom + 6 + 'px';
      },
    });
  }

  function renderPrompt(S) {
    const pr = S.prompt && S.prompt.kind !== 'download' ? S.prompt : null;
    const open = C.pop.get('prompt');
    if (open && (!pr || +open.el.dataset.id !== pr.id)) C.pop.close('prompt');
    if (pr && !C.pop.has('prompt') && dismissedPrompt !== pr.id && !C.pop.anyExclusive()) showPrompt();
  }

  /* ---- spaces chip ---- */
  function renderChip(S) {
    const spaces = S.spaces || [];
    chip.hidden = spaces.length < 2;
    if (chip.hidden) return;
    const cur = spaces[S.space_index] || spaces.find((s) => s.active) || spaces[0];
    const sig = cur.name;
    if (lastSig.chip === sig) return;
    lastSig.chip = sig;
    chip.replaceChildren(h('span', null, cur.name), h('span', { html: icon('chevdown', 12) }));
  }

  function openSpaces() {
    const S = C.S;
    const el = h('div', { class: 'spaces', role: 'menu' }, (S.spaces || []).map((sp, i) =>
      h('button', { class: 'mi', role: 'menuitem', onclick: () => { C.pop.close('spaces'); post({ cmd: 'menu', action: 'space:' + i }); } },
        h('span', { class: 'tick', html: i === S.space_index ? icon('check', 14) : '' }), h('span', { class: 'grow' }, sp.name))));
    C.pop.show('spaces', el, {
      keep: (t) => chip.contains(t),
      place: (n) => { const r = chip.getBoundingClientRect(); n.style.left = r.left + 'px'; n.style.top = r.bottom + 4 + 'px'; },
    });
  }

  /* ---- site card: what this site may use ---- */
  const KIND_LABEL = { notifications: 'Notifications', camera: 'Camera', microphone: 'Microphone', location: 'Location', clipboard: 'Clipboard', 'motion sensors': 'Motion sensors',
    'automatic downloads': 'Automatic downloads', 'file editing': 'File editing', autoplay: 'Autoplay', fonts: 'Fonts', 'midi devices': 'MIDI devices', 'window management': 'Window management', 'storage and other': 'Storage and other' };
  const WORD = { ask: 'Ask', allow: 'Allow', block: 'Block' };

  function openSite() {
    const site = C.S.site;
    if (!site) return;
    const row = (k) => {
      const sel = h('select', { class: 'select', 'aria-label': KIND_LABEL[k.kind] || k.kind },
        h('option', { value: 'ask' }, 'Default (' + WORD[k.default] + ')'),
        h('option', { value: 'allow' }, 'Allow'),
        h('option', { value: 'block' }, 'Block'));
      sel.value = k.site || 'ask';
      sel.addEventListener('change', () => post({ cmd: 'site-set', host: site.host, kind: k.kind, decision: sel.value }));
      return h('div', { class: 'srow' }, h('span', { class: 'grow' }, KIND_LABEL[k.kind] || k.kind), sel);
    };
    const el = h('div', { class: 'site', role: 'dialog' },
      h('div', { class: 'host' }, site.host),
      site.kinds.map(row),
      h('div', { class: 'sep' }),
      h('button', { class: 'mi', onclick: () => { C.pop.close('site'); post({ cmd: 'site-settings' }); } }, h('span', { class: 'grow' }, 'All site settings')));
    C.pop.show('site', el, {
      keep: (t) => document.getElementById('field-icon').contains(t),
      place: (n) => { const r = document.getElementById('field').getBoundingClientRect(); n.style.left = r.left + 'px'; n.style.top = r.bottom + 6 + 'px'; },
    });
  }

  /* ---- install as app: Rust answers 'app-install-start' with the page's name, address and icon,
     or with null when the page is internal and has no site to install ---- */
  function appInstall(info) {
    const place = (n) => { n.style.right = '8px'; n.style.top = below() + 'px'; };
    const close = () => C.pop.close('app-install');
    if (!info) {
      const ok = h('button', { class: 'btn primary', onclick: close }, 'OK');
      C.pop.show('app-install', h('div', { class: 'appdlg', role: 'alertdialog', 'aria-label': 'Install as app' },
        h('div', { class: 'q' }, 'This page cannot be installed as an app. Open a website first.'),
        h('div', { class: 'row' }, ok)), { place });
      ok.focus();
      return;
    }
    const input = h('input', { class: 'input', type: 'text', value: info.name || '', maxlength: '80', spellcheck: 'false', autocomplete: 'off', 'aria-label': 'App name' });
    const install = h('button', { class: 'btn primary' }, 'Install');
    const send = () => {
      const name = input.value.trim();
      if (!name) return;
      close();
      post({ cmd: 'app-install', name });
    };
    const sync = () => { install.disabled = !input.value.trim(); };
    input.addEventListener('input', sync);
    // Escape needs no handler here: the popup manager closes every open popup on it.
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); send(); } });
    install.addEventListener('click', send);
    sync();
    const ico = h('div', { class: 'aico' });
    const globe = () => { ico.innerHTML = icon('globe', 32); };
    if (info.icon) ico.appendChild(h('img', { src: info.icon, alt: '', onerror: globe }));
    else globe();
    C.pop.show('app-install', h('div', { class: 'appdlg', role: 'dialog', 'aria-label': 'Install as app' },
      h('div', { class: 'head' }, 'Install as app'),
      h('div', { class: 'app' }, ico, h('div', { class: 'afields' }, input, h('div', { class: 'aurl', title: info.url }, info.url))),
      h('div', { class: 'row' }, h('button', { class: 'btn', onclick: close }, 'Cancel'), install)), { place });
    input.focus();
    input.select();
  }

  /* ---- extensions panel: every extension, open one or pin it to the toolbar ---- */
  let extBtn;
  let extSig = '';
  function extList() { return (C.S && C.S.extensions) || []; }
  function openExtensions() {
    extSig = '';
    C.pop.show('exts', h('div', { class: 'exts', role: 'menu' }), {
      keep: (t) => extBtn.contains(t),
      place: (n) => {
        n.style.right = Math.max(4, window.innerWidth - extBtn.getBoundingClientRect().right) + 'px';
        n.style.top = below() + 'px';
      },
    });
    renderExtPanel();
  }
  function renderExtPanel() {
    const p = C.pop.get('exts');
    if (!p) return;
    const list = extList();
    const sig = JSON.stringify(list.map((x) => [x.id, x.name, x.pinned, !!x.icon]));
    if (sig === extSig) return;
    extSig = sig;
    p.el.replaceChildren(
      h('div', { class: 'pop-label' }, 'Extensions'),
      ...list.map((x) => h('div', { class: 'xrow' },
        h('button', { class: 'xrun', role: 'menuitem', title: x.popup ? 'Open ' + x.name : x.name, onclick: (e) => {
          const r = e.currentTarget.getBoundingClientRect();
          C.pop.close('exts');
          post({ cmd: 'ext-click', id: x.id, left: Math.round(r.left), right: Math.round(r.right), bottom: Math.round(r.bottom) });
        } }, h('span', { class: 'xic' }, C.extIcon(x)), h('span', { class: 'grow' }, x.name)),
        h('button', {
          class: 'ibtn xpin' + (x.pinned ? ' on' : ''), html: icon('pin', 14),
          title: x.pinned ? 'Unpin from the toolbar' : 'Pin to the toolbar', 'aria-label': (x.pinned ? 'Unpin ' : 'Pin ') + x.name, 'aria-pressed': String(!!x.pinned),
          onclick: () => post({ cmd: 'ext-pin', id: x.id, pinned: !x.pinned }),
        }))),
      h('div', { class: 'sep' }),
      h('button', { class: 'mi', role: 'menuitem', onclick: () => { C.pop.close('exts'); post({ cmd: 'menu', action: 'extensions' }); } },
        h('span', { class: 'xic', html: icon('puzzle', 14) }), h('span', { class: 'grow' }, 'Manage extensions')));
  }

  C.panels = {
    showPrompt,
    openSite,
    openExtensions,
    openDownloads,
    render(S) {
      renderDlButton(S);
      extBtn.hidden = !(S.extensions || []).length;
      if (extBtn.hidden) C.pop.close('exts');
      else renderExtPanel();
      renderChip(S);
      renderPrompt(S);
      const z = document.getElementById('zoom-val');
      if (z) z.textContent = (S.zoom || 100) + '%';
    },
    init() {
      menuBtn = document.getElementById('menu-btn');
      dlBtn = document.getElementById('dl-btn');
      extBtn = document.getElementById('ext-btn');
      extBtn.addEventListener('click', () => (C.pop.has('exts') ? C.pop.close('exts') : openExtensions()));
      U.define({ appInstall });
      chip = document.getElementById('space-chip');
      menuBtn.addEventListener('click', () => (C.pop.has('menu') ? C.pop.close('menu') : openMenu()));
      dlBtn.addEventListener('click', () => (C.pop.has('downloads') ? C.pop.close('downloads') : openDownloads()));
      chip.addEventListener('click', () => (C.pop.has('spaces') ? C.pop.close('spaces') : openSpaces()));
    },
  };
})();
