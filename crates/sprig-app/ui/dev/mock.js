/* Dev harness for chrome.html: a fake window.ipc plus a small control panel. Rust never serves ui/dev. */
(function () {
  'use strict';
  const log = [];
  let rects = [];
  let showRects = false;
  const ev = (fn, ...a) => { try { window.sprig[fn](...a); } catch (e) { console.error(e); } };

  const fav = (ch, color) => 'data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" rx="4" fill="' + color + '"/><text x="8" y="12" font-size="10" font-family="Segoe UI" font-weight="700" text-anchor="middle" fill="#fff">' + ch + '</text></svg>');

  let nextId = 20;
  const T = (id, title, url, o) => Object.assign({ id, title, url, display_url: url.replace(/^https?:\/\//, ''), favicon: null, loading: false, pinned: false, group: null, sleeping: false, audible: false, crashed: false, active: false }, o);
  const S = {
    theme: 'light', accent: '#0067c0', maximized: false, compact: false,
    tabs: [
      T(1, 'Mail', 'https://mail.example.com/inbox', { pinned: true, favicon: fav('M', '#d93025') }),
      T(2, 'Calendar', 'https://calendar.example.com/', { pinned: true, favicon: fav('C', '#1a73e8') }),
      T(3, 'Sprig: plan for a minimalist browser', 'https://example.com/sprig/plan', { group: 'Work', active: true, favicon: fav('S', '#188038') }),
      T(4, 'Pull requests · sprig', 'https://github.com/example/sprig/pulls', { group: 'Work' }),
      T(5, 'Design notes', 'https://notes.example.com/design', { group: 'Work', favicon: fav('N', '#f9ab00') }),
      T(6, 'The Rust Programming Language', 'https://doc.rust-lang.org/book/', { loading: true }),
      T(7, 'lofi hip hop radio - beats to relax', 'https://video.example.com/watch?v=1', { audible: true, favicon: fav('V', '#c5221f') }),
      T(8, 'Old documentation (asleep)', 'https://docs.example.org/old', { sleeping: true }),
      T(9, 'Crashed page', 'https://crash.example.net/', { crashed: true }),
      T(10, 'A very long page title that has to be truncated with an ellipsis in the strip', 'https://long.example.com/a/b/c', { favicon: fav('L', '#5f6368') }),
      T(11, 'New tab', 'sprig://newtab', { display_url: '' }),
    ],
    active: 3, back: true, forward: false, loading: false, display_url: 'example.com/sprig/plan', secure: true, editing_default: false,
    extensions: [
      { id: 'ublock', name: 'uBlock Origin Lite', icon: fav('u', '#800000'), popup: true },
      { id: 'dark', name: 'Dark Reader', icon: null, popup: true },
      { id: 'pw', name: 'Password helper', icon: null, popup: false },
    ],
    downloads: [], prompt: null,
    spaces: [{ name: 'Personal', active: true }], space_index: 0, zoom: 100,
  };
  window.__S = S;

  function sync() {
    const a = S.tabs.find((t) => t.id === S.active);
    S.tabs.forEach((t) => { t.active = t.id === S.active; });
    if (a) { S.display_url = a.display_url; S.secure = /^https:/.test(a.url); S.loading = a.loading; }
    ev('state', JSON.parse(JSON.stringify(S)));
  }

  const HIST = [
    { url: 'https://doc.rust-lang.org/book/', title: 'The Rust Programming Language' },
    { url: 'https://github.com/example/sprig', title: 'example/sprig: a minimalist browser' },
    { url: 'https://news.example.com/', title: 'Example News' },
    { url: 'https://docs.example.org/webview2', title: 'WebView2 documentation' },
    { url: 'https://crates.io/crates/wry', title: 'wry - crates.io' },
    { url: 'https://www.rust-lang.org/', title: 'Rust' },
  ];
  function suggest(q) {
    const w = q.toLowerCase().split(/\s+/).filter(Boolean);
    const ok = (x) => w.every((s) => (x.title + ' ' + x.url).toLowerCase().includes(s));
    const items = [];
    if (q.trim()) items.push({ kind: 'search', url: 'https://duckduckgo.com/?q=' + encodeURIComponent(q), title: q });
    S.tabs.filter((t) => t.url.startsWith('http') && ok(t)).slice(0, 2).forEach((t) => items.push({ kind: 'tab', url: t.url, title: t.title }));
    HIST.filter(ok).forEach((x) => items.push({ kind: 'history', url: x.url, title: x.title }));
    if (/^[\w-]+\.[a-z]{2,}/i.test(q)) items.push({ kind: 'url', url: 'https://' + q, title: '' });
    if (q.toLowerCase().startsWith('rust')) items.push({ kind: 'site', url: 'https://www.rust-lang.org/', title: 'rust-lang.org' });
    return items.slice(0, 9);
  }

  const idx = (id) => S.tabs.findIndex((t) => t.id === id);
  const pinnedCount = () => S.tabs.filter((t) => t.pinned).length;
  function closeTab(id) {
    const i = idx(id);
    if (i < 0) return;
    S.tabs.splice(i, 1);
    if (S.active === id) S.active = (S.tabs[i] || S.tabs[i - 1] || {}).id || null;
    if (!S.tabs.length) { S.tabs.push(T(nextId++, 'New tab', 'sprig://newtab', { display_url: '' })); S.active = S.tabs[0].id; }
  }
  function loadUrl(url) {
    const t = S.tabs.find((x) => x.id === S.active);
    if (!t) return;
    const full = /^https?:\/\//.test(url) ? url : /^[\w-]+\.[a-z]{2,}/i.test(url) ? 'https://' + url : 'https://duckduckgo.com/?q=' + encodeURIComponent(url);
    t.url = full; t.display_url = full.replace(/^https?:\/\//, ''); t.title = t.display_url; t.loading = true;
    sync();
    setTimeout(() => { t.loading = false; t.title = 'Loaded: ' + t.display_url; sync(); }, 1200);
  }

  function menuTab(id, action) {
    const i = idx(id);
    const t = S.tabs[i];
    if (!t) return;
    if (action === 'close') closeTab(id);
    else if (action === 'close-others') S.tabs = S.tabs.filter((x) => x.id === id || x.pinned), (S.active = id);
    else if (action === 'close-right') S.tabs = S.tabs.filter((x, j) => j <= i || x.pinned);
    else if (action === 'duplicate') S.tabs.splice(i + 1, 0, Object.assign({}, t, { id: nextId++, active: false }));
    else if (action === 'new-right') S.tabs.splice(i + 1, 0, T(nextId++, 'New tab', 'sprig://newtab', { display_url: '' }));
    else if (action === 'pin' || action === 'unpin') {
      t.pinned = action === 'pin';
      S.tabs.splice(i, 1);
      S.tabs.splice(t.pinned ? pinnedCount() : pinnedCount(), 0, t);
    } else if (action === 'sleep') t.sleeping = true;
    else if (action === 'reload') { t.loading = true; setTimeout(() => { t.loading = false; sync(); }, 900); }
    if (!S.tabs.some((x) => x.id === S.active)) S.active = (S.tabs[0] || {}).id;
  }

  function addDownloads() {
    S.downloads = [
      { id: 1, filename: 'sprig-installer-0.3.1-x64.msi', received: 23.4e6, total: 52e6, state: 'progress' },
      { id: 2, filename: 'quarterly-report-final-v2 (1).pdf', received: 4.2e6, total: 4.2e6, state: 'done' },
      { id: 3, filename: 'photo-archive.zip', received: 1e6, total: 90e6, state: 'failed' },
    ];
    clearInterval(addDownloads.t);
    addDownloads.t = setInterval(() => {
      const d = S.downloads.find((x) => x.id === 1);
      if (!d || d.state !== 'progress') return clearInterval(addDownloads.t);
      d.received = Math.min(d.total, d.received + 1.5e6);
      if (d.received >= d.total) d.state = 'done';
      sync();
    }, 700);
  }

  const handlers = {
    ready: () => sync(),
    'tab-activate': (m) => { S.active = m.id; sync(); },
    'tab-close': (m) => { closeTab(m.id); sync(); },
    'tab-new': () => { const t = T(nextId++, 'New tab', 'sprig://newtab', { display_url: '' }); S.tabs.push(t); S.active = t.id; sync(); },
    'tab-move': (m) => {
      const i = idx(m.id); const t = S.tabs[i];
      const p = pinnedCount();
      let to = m.to;
      to = t.pinned ? Math.min(to, p - 1) : Math.max(to, p);
      S.tabs.splice(i, 1); S.tabs.splice(to, 0, t); sync();
    },
    'tab-menu': (m) => { menuTab(m.id, m.action); sync(); },
    nav: (m) => loadUrl(m.url),
    'switch-url': (m) => { const t = S.tabs.find((x) => x.url === m.url); if (t) { S.active = t.id; sync(); } },
    suggest: (m) => setTimeout(() => ev('suggestions', { seq: m.seq, items: suggest(m.q) }), 40),
    back: () => {}, forward: () => {}, reload: () => loadUrl(S.display_url || 'example.com'),
    stop: () => { const t = S.tabs.find((x) => x.id === S.active); if (t) { t.loading = false; sync(); } },
    maximize: () => { S.maximized = !S.maximized; sync(); },
    menu: (m) => {
      if (m.action === 'zoom-in') S.zoom = Math.min(500, S.zoom + 10);
      else if (m.action === 'zoom-out') S.zoom = Math.max(25, S.zoom - 10);
      else if (m.action === 'zoom-reset') S.zoom = 100;
      else if (m.action === 'find') setTimeout(() => ev('find', { open: true }), 0);
      else if (m.action.startsWith('space:')) { S.space_index = +m.action.slice(6); S.spaces.forEach((s, i) => { s.active = i === S.space_index; }); }
      sync();
    },
    find: (m) => ev('findResult', { count: m.text ? 7 : 0, index: m.text ? 2 : 0 }),
    download: (m) => { if (m.action === 'remove' || m.action === 'cancel') { S.downloads = S.downloads.filter((d) => d.id !== m.id); sync(); } },
    permission: () => { S.prompt = null; sync(); },
    // Like Rust: internal pages cannot become apps; any other page offers its title, address and favicon.
    'app-install-start': () => {
      const t = S.tabs.find((x) => x.id === S.active);
      setTimeout(() => ev('appInstall', !t || /^sprig:/.test(t.url) ? null : { name: t.title, url: t.url, icon: t.favicon }), 60);
    },
    overlay: (m) => { rects = m.open ? m.rects || [] : []; paintRects(); },
  };

  window.ipc = {
    postMessage(s) {
      const m = JSON.parse(s);
      log.push(m);
      if (log.length > 14) log.shift();
      paintLog();
      if (handlers[m.cmd]) handlers[m.cmd](m);
    },
  };

  /* ---- dev panel and fake page ---- */
  let rectLayer, logEl;
  function paintRects() {
    rectLayer.replaceChildren(...(showRects ? rects : []).map((r) => {
      const d = document.createElement('div');
      d.style.cssText = 'position:fixed;border:1px dashed #e0245e;pointer-events:none;left:' + r[0] + 'px;top:' + r[1] + 'px;width:' + r[2] + 'px;height:' + r[3] + 'px;z-index:99';
      return d;
    }));
    const el = document.getElementById('dev-ov');
    if (el) el.textContent = 'overlay: ' + (rects.length ? rects.length + ' rect(s)' : 'closed');
  }
  function paintLog() {
    if (logEl) logEl.textContent = log.slice(-8).map((m) => JSON.stringify(m)).join('\n');
  }

  window.addEventListener('DOMContentLoaded', () => {
    const style = document.createElement('style');
    style.textContent = `
      html,body{pointer-events:none} #strip,#layer .pop,#fakepage{pointer-events:auto} #catcher{pointer-events:none}
      #fakepage{position:fixed;left:0;right:0;bottom:0;top:var(--strip-h,76px);background:var(--page-bg,#fff);color:#333;padding:30px;z-index:1;font:14px Segoe UI,sans-serif}
      :root[data-theme=dark] #fakepage{--page-bg:#161616;color:#aaa}
      #devpanel{position:fixed;left:8px;bottom:8px;z-index:200;width:330px;background:#222;color:#ddd;font:11px Consolas,monospace;border-radius:8px;padding:8px;pointer-events:auto;opacity:.95}
      #devpanel button{font:11px Segoe UI;margin:2px;padding:3px 7px;border-radius:4px;border:1px solid #555;background:#333;color:#eee;cursor:pointer}
      #devpanel pre{margin:6px 0 0;white-space:pre-wrap;max-height:120px;overflow:auto;font-size:10px;color:#9c9}`;
    document.head.appendChild(style);
    const page = document.createElement('div');
    page.id = 'fakepage';
    page.innerHTML = '<h2>Page content</h2><p>Clicking here while a popup is open calls sprig.dismiss(), like Rust does.</p>';
    page.addEventListener('pointerdown', () => { if (rects.length) ev('dismiss'); });
    document.body.prepend(page);
    rectLayer = document.createElement('div');
    document.body.appendChild(rectLayer);

    const p = document.createElement('div');
    p.id = 'devpanel';
    const b = (label, fn) => { const e = document.createElement('button'); e.textContent = label; e.onclick = fn; p.appendChild(e); };
    b('theme', () => { S.theme = S.theme === 'dark' ? 'light' : 'dark'; sync(); });
    b('compact', () => { S.compact = !S.compact; sync(); });
    b('maximized', () => { S.maximized = !S.maximized; sync(); });
    b('spaces 1/3', () => { S.spaces = S.spaces.length > 1 ? [{ name: 'Personal', active: true }] : [{ name: 'Personal', active: true }, { name: 'Work', active: false }, { name: 'Research', active: false }]; S.space_index = 0; sync(); });
    b('+tabs', () => { for (let i = 0; i < 6; i++) S.tabs.push(T(nextId++, 'Extra tab ' + nextId, 'https://example.com/' + nextId)); sync(); });
    b('downloads', () => { addDownloads(); sync(); });
    b('clear dl', () => { S.downloads = []; sync(); });
    b('camera prompt', () => { S.prompt = { id: nextId++, origin: 'meet.example.com', kind: 'camera', tab: S.active }; sync(); });
    b('location prompt', () => { S.prompt = { id: nextId++, origin: 'maps.example.com', kind: 'location', tab: S.active }; sync(); });
    b('switcher recent', () => ev('switcher', { mode: 'recent', index: 1, items: S.tabs.slice(0, 6).map((t) => ({ id: t.id, title: t.title, url: t.url, favicon: t.favicon })) }));
    b('switcher next', () => ev('switcherMove', 2));
    b('switcher close', () => ev('switcherClose'));
    b('tab search', () => ev('switcher', { mode: 'search', index: 0, items: S.tabs.map((t) => ({ id: t.id, title: t.title, url: t.url, favicon: t.favicon })) }));
    b('find', () => ev('find', { open: true }));
    b('focus addr', () => ev('focusAddress'));
    b('install app', () => ev('appInstall', { name: 'WhatsApp', url: 'https://web.whatsapp.com/', icon: fav('W', '#25d366') }));
    b('install: internal', () => ev('appInstall', null));
    b('rects', () => { showRects = !showRects; paintRects(); });
    const ov = document.createElement('div'); ov.id = 'dev-ov'; ov.textContent = 'overlay: closed'; p.appendChild(ov);
    logEl = document.createElement('pre'); p.appendChild(logEl);
    document.body.appendChild(p);
    // Query switches for scripted captures: ?theme=dark&compact=1&collapse
    const q = new URLSearchParams(location.search);
    if (q.get('theme')) S.theme = q.get('theme');
    if (q.has('compact')) S.compact = true;
    if (q.has('hidepanel')) p.hidden = true;
    sync();
  });
})();
