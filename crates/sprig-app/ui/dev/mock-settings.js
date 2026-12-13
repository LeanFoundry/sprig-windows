/* Dev harness for settings.html: fake window.ipc answering like Rust would. */
(function () {
  'use strict';
  const ev = (fn, ...a) => window.sprig[fn](...a);
  let failNext = false;
  const log = [];

  const commands = [
    ['new-tab', 'New tab', 'Ctrl+T'], ['close-tab', 'Close tab', 'Ctrl+W'], ['reopen-tab', 'Reopen closed tab', 'Ctrl+Shift+T'],
    ['next-tab', 'Next tab', 'Ctrl+Tab'], ['prev-tab', 'Previous tab', 'Ctrl+Shift+Tab'], ['focus-address', 'Focus the address field', 'Ctrl+L'],
    ['find', 'Find in page', 'Ctrl+F'], ['tab-search', 'Search tabs', 'Ctrl+K'], ['reload', 'Reload', 'Ctrl+R'], ['zoom-in', 'Zoom in', 'Ctrl+='],
    ['zoom-out', 'Zoom out', 'Ctrl+-'], ['reader', 'Reader view', 'Ctrl+Shift+R'], ['print', 'Print', 'Ctrl+P'], ['downloads', 'Downloads', 'Ctrl+J'],
  ].map(([id, label, def]) => ({ id, label, default: def, current: def }));

  const D = {
    settings: {
      search_url: 'https://www.google.com/search?q=%s', theme: 'system', tab_sleep_minutes: 15, restore_session: true, spellcheck: false,
      site_search: [{ keyword: 'g', url: 'https://www.google.com/search?q=%s' }, { keyword: 'w', url: 'https://en.wikipedia.org/w/index.php?search=%s' }, { keyword: 'gh', url: 'https://github.com/search?q=%s' }],
      shortcuts: { 'tab-search': 'Ctrl+Shift+K' }, content_blocker_offered: true, strip_tracking_on_copy: true,
    },
    spaces: [{ name: 'Personal' }, { name: 'Work' }],
    extensions: [
      { id: 'abcdefghijklmnopabcdefghijklmnop', name: 'Dark Reader', version: '4.9.88', enabled: true, pinned: true, description: 'Dark mode for every website. Take care of your eyes.', permissions: ['storage', 'tabs', 'scripting', 'contextMenus'], host_permissions: ['<all_urls>'], options: true },
      { id: 'bcdefghijklmnopabcdefghijklmnopa', name: 'Password helper', version: '1.2.0', enabled: false, pinned: false, description: 'Fills in saved logins.', permissions: ['activeTab', 'storage'], host_permissions: [], options: false },
    ],
    commands, version: '0.3.1', webview_version: '130.0.2849.80', data_dir: 'C:\\Users\\fajar\\AppData\\Local\\Sprig',
    default_browser: { default: false, here: false },
    apps: [{ id: 'whatsapp', name: 'WhatsApp', url: 'https://web.whatsapp.com/', space: 'personal', icon: 'data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><rect width="64" height="64" rx="14" fill="#25d366"/><text x="32" y="44" font-size="34" font-family="Segoe UI" font-weight="700" text-anchor="middle" fill="#fff">W</text></svg>') },
      { id: 'notes', name: 'Notes', url: 'https://notes.example.com/', space: 'work', icon: null }],
  };
  D.commands[7].current = 'Ctrl+Shift+K';

  const ext = () => D.extensions;
  const handlers = {
    'get-settings': () => ev('settings', JSON.parse(JSON.stringify(D))),
    set: (m) => {
      setTimeout(() => {
        if (failNext) { failNext = false; ev('settingsSaved', { key: m.key, ok: false, error: 'Could not write settings.json (access denied).' }); return; }
        D.settings[m.key] = m.value;
        ev('settingsSaved', { key: m.key, ok: true });
      }, 120);
    },
    'space-add': (m) => D.spaces.push({ name: m.name }),
    'space-rename': (m) => { D.spaces[m.index].name = m.name; },
    'space-remove': (m) => D.spaces.splice(m.index, 1),
    'ext-install': (m) => {
      if (/bad/i.test(m.input)) return setTimeout(() => ev('extInstall', { ok: false, error: 'Could not download the extension (404).' }), 500);
      const ub = /ddkjiahejlhfcafbddmgiahcphecmpfh/.test(m.input);
      setTimeout(() => ev('extConfirm', { id: ub ? 'ddkjiahejlhfcafbddmgiahcphecmpfh' : 'zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz', name: ub ? 'uBlock Origin Lite' : 'Sample extension', version: ub ? '2025.1020.1' : '1.0', permissions: ub ? ['declarativeNetRequest', 'scripting', 'storage', 'tabs'] : ['storage'], host_permissions: ub ? ['<all_urls>'] : ['https://*.example.com/*'] }), 400);
    },
    'ext-confirm': (m) => {
      if (!m.accept) return;
      const ub = m.id.startsWith('ddkj');
      D.extensions.push({ id: m.id, name: ub ? 'uBlock Origin Lite' : 'Sample extension', version: '1.0', enabled: true, pinned: true, description: ub ? 'An efficient blocker for Chromium-based browsers.' : '', permissions: [], host_permissions: [], options: ub });
      setTimeout(() => ev('extInstall', { ok: true, name: ub ? 'uBlock Origin Lite' : 'Sample extension' }), 500);
    },
    'ext-toggle': (m) => { ext().find((x) => x.id === m.id).enabled = m.enabled; },
    'ext-pin': (m) => { ext().find((x) => x.id === m.id).pinned = m.pinned; },
    'ext-remove': (m) => { D.extensions = D.extensions.filter((x) => x.id !== m.id); },
    'ext-update-check': () => setTimeout(() => ev('extUpdates', { updated: ['Dark Reader'] }), 800),
    'default-browser': () => setTimeout(() => { D.default_browser = { default: true, here: true }; ev('settings', JSON.parse(JSON.stringify(D))); }, 600),
    'app-rename': (m) => { D.apps.find((a) => a.id === m.id).name = m.name; },
    'app-remove': (m) => { D.apps = D.apps.filter((a) => a.id !== m.id); },
  };

  window.ipc = {
    postMessage(s) {
      const m = JSON.parse(s);
      log.push(m);
      const pre = document.getElementById('dev-log');
      if (pre) pre.textContent = log.slice(-8).map((x) => JSON.stringify(x)).join('\n');
      if (handlers[m.cmd]) handlers[m.cmd](m);
    },
  };

  window.addEventListener('DOMContentLoaded', () => {
    const p = document.createElement('div');
    p.style.cssText = 'position:fixed;right:8px;bottom:8px;z-index:100;width:340px;background:#222;color:#ddd;font:11px Consolas,monospace;border-radius:8px;padding:8px';
    const b = (label, fn) => { const e = document.createElement('button'); e.textContent = label; e.style.cssText = 'font:11px Segoe UI;margin:2px;padding:3px 7px;border-radius:4px;border:1px solid #555;background:#333;color:#eee'; e.onclick = fn; p.appendChild(e); };
    b('theme', () => ev('theme', document.documentElement.dataset.theme === 'dark' ? 'light' : 'dark'));
    b('fail next save', () => { failNext = true; });
    b('no extensions', () => { D.extensions = []; ev('settings', JSON.parse(JSON.stringify(D))); });
    b('no apps', () => { D.apps = []; ev('settings', JSON.parse(JSON.stringify(D))); });
    const pre = document.createElement('pre');
    pre.id = 'dev-log';
    pre.style.cssText = 'margin:6px 0 0;white-space:pre-wrap;max-height:110px;overflow:auto;font-size:10px;color:#9c9';
    p.appendChild(pre);
    document.body.appendChild(p);
    const q = new URLSearchParams(location.search);
    if (q.get('theme')) ev('theme', q.get('theme'));
    if (q.has('hidepanel')) p.hidden = true;
  });
})();
