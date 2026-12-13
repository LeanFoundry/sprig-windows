/* Extensions section, the install confirmation dialog and the extension callbacks. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  const UBLOCK_ID = 'ddkjiahejlhfcafbddmgiahcphecmpfh';
  const PERM = {
    tabs: 'See the titles and addresses of your tabs', activeTab: 'Access the tab you are on when you click it', storage: 'Store its own data',
    unlimitedStorage: 'Store a large amount of data', cookies: 'Read and change cookies', history: 'Read and change your history', bookmarks: 'Read and change bookmarks',
    downloads: 'Manage downloads', notifications: 'Show notifications', webRequest: 'See the requests pages make', webRequestBlocking: 'Block or change requests',
    declarativeNetRequest: 'Block content on pages', declarativeNetRequestWithHostAccess: 'Block content on the sites it can access', declarativeNetRequestFeedback: 'See which rules blocked content',
    scripting: 'Run scripts on pages', contextMenus: 'Add items to the right-click menu', clipboardRead: 'Read what you copied', clipboardWrite: 'Copy to the clipboard',
    alarms: 'Run tasks on a schedule', webNavigation: 'See how pages navigate', idle: 'Know when you are idle', management: 'Manage other extensions',
    nativeMessaging: 'Talk to programs on this computer', offscreen: 'Run hidden pages', sidePanel: 'Show a side panel', tabGroups: 'Manage tab groups', geolocation: 'Know your location',
  };
  const ALL = new Set(['<all_urls>', '*://*/*', 'http://*/*', 'https://*/*', 'http://*/', 'https://*/']);

  function permItems(perms, hosts) {
    const out = (perms || []).map((p) => h('li', { title: p }, PERM[p] || p));
    (hosts || []).forEach((p) => out.push(h('li', { title: p }, ALL.has(p) ? 'Read and change data on all websites' : 'Read and change data on ' + p)));
    return out;
  }

  let msg = null; // {text, kind}
  let installing = false;
  let checking = false;
  let updMsg = '';

  const installed = () => (St.data.extensions || []).some((x) => x.id === UBLOCK_ID || /ublock origin lite/i.test(x.name || ''));

  function install(input) {
    input = (input || '').trim();
    if (!input) { msg = { text: 'Enter a Web Store address or a 32-letter extension ID.', kind: 'err' }; St.render(true); return; }
    installing = true;
    msg = { text: 'Installing\u2026', kind: '' };
    post({ cmd: 'ext-install', input });
    St.render(true);
  }

  function addRow() {
    const input = h('input', { class: 'input grow', placeholder: 'Web Store address or 32-letter ID', 'aria-label': 'Extension address or ID', spellcheck: 'false' });
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !installing) install(input.value); });
    return {
      label: 'Add an extension', desc: 'Paste a Chrome Web Store address or an extension ID.', kw: 'install chrome web store crx', block: true,
      ctl: () => [h('div', { class: 'preset-line' }, input, h('button', { class: 'btn primary', disabled: installing, onclick: () => install(input.value) }, 'Add'))],
    };
  }

  function updateRow() {
    return {
      label: 'Updates', desc: updMsg || 'Check whether newer versions of your extensions are available.', kw: 'update check version',
      ctl: () => h('button', { class: 'btn small', disabled: checking, onclick: () => { checking = true; updMsg = 'Checking\u2026'; post({ cmd: 'ext-update-check' }); St.render(true); } }, 'Check for updates'),
    };
  }

  function extRow(x) {
    const perms = (x.permissions || []).length + (x.host_permissions || []).length;
    return {
      label: x.name, desc: x.description, kw: 'extension ' + (x.description || ''),
      custom: () => h('div', { class: 'ext-card' + (x.enabled ? '' : ' off'), style: 'width:100%' },
        h('div', { class: 'ext-ico', style: { background: 'hsl(' + U.hue(x.name || x.id) + ' 40% 46%)' } }, ((x.name || '?').trim()[0] || '?').toUpperCase()),
        h('div', { class: 'ext-main' },
          h('div', { class: 'ext-name' }, x.name, x.version ? h('small', null, 'Version ' + x.version) : null),
          x.description ? h('div', { class: 'desc', style: 'color:var(--muted);margin-top:2px' }, x.description) : null,
          h('div', { class: 'ext-ctls' },
            h('label', null, (() => { const b = h('button', { class: 'switch', role: 'switch', 'aria-checked': String(!!x.enabled), 'aria-label': 'Enable ' + x.name });
              b.addEventListener('click', () => { x.enabled = !x.enabled; post({ cmd: 'ext-toggle', id: x.id, enabled: x.enabled }); St.render(true); }); return b; })(), 'Enabled'),
            h('label', null, (() => { const b = h('button', { class: 'switch', role: 'switch', 'aria-checked': String(!!x.pinned), 'aria-label': 'Pin ' + x.name + ' to the toolbar' });
              b.addEventListener('click', () => { x.pinned = !x.pinned; post({ cmd: 'ext-pin', id: x.id, pinned: x.pinned }); St.render(true); }); return b; })(), 'Pin to the toolbar'),
            x.options ? h('button', { class: 'btn small', onclick: () => post({ cmd: 'ext-options', id: x.id }) }, 'Options') : null,
            St.confirmBtn('Remove', 'Remove it?', () => { post({ cmd: 'ext-remove', id: x.id }); St.data.extensions = St.data.extensions.filter((e) => e.id !== x.id); St.render(true); St.refreshSoon(); })),
          perms ? h('details', { class: 'ext-perms' }, h('summary', null, 'Permissions (' + perms + ')'), h('ul', null, permItems(x.permissions, x.host_permissions))) : null)),
    };
  }

  function cta() {
    return h('div', { class: 'ublock-cta' },
      h('div', { class: 'text' }, h('div', { class: 'label', style: 'font-weight:600' }, 'uBlock Origin Lite'), h('div', { class: 'desc', style: 'color:var(--muted)' }, 'Blocks ads and trackers on the pages you visit.')),
      h('button', { class: 'btn primary', disabled: installing, onclick: () => install(UBLOCK_ID) }, 'Add uBlock Origin Lite'));
  }

  St.addSection({
    id: 'extensions', label: 'Extensions',
    rows: () => {
      const list = St.data.extensions || [];
      const rows = [];
      if (!installed()) rows.push({ free: cta });
      rows.push(addRow());
      const shown = msg || (St.data.ext_notice ? { text: St.data.ext_notice, kind: 'err' } : null);
      if (shown) rows.push({ free: () => h('div', { class: 'status ' + (shown.kind || ''), style: 'display:block;margin:-6px 4px 14px' }, shown.text) });
      rows.push(updateRow());
      rows.push({ heading: 'Installed' });
      if (list.length) rows.push(...list.map(extRow));
      else rows.push({ label: 'No extensions installed.', custom: () => h('div', { class: 'empty', style: 'width:100%;padding:8px' }, 'No extensions installed.') });
      return rows;
    },
  });

  /* ---- install confirmation ---- */
  function closeDialog() {
    const s = document.getElementById('scrim');
    if (s) s.remove();
    window.removeEventListener('keydown', dlgKey, true);
  }
  function dlgKey(e) { if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); const b = document.querySelector('#scrim [data-cancel]'); if (b) b.click(); } }

  St.extConfirm = function (p) {
    closeDialog();
    const decide = (accept) => { closeDialog(); post({ cmd: 'ext-confirm', id: p.id, accept }); if (!accept) { installing = false; msg = { text: 'Installation cancelled.', kind: '' }; St.render(true); } };
    const items = permItems(p.permissions, p.host_permissions);
    const dlg = h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Add extension' },
      h('h4', null, 'Add \u201c' + p.name + '\u201d?'),
      h('div', { class: 'sub' }, p.version ? 'Version ' + p.version : ''),
      items.length ? [h('div', null, 'It will be able to:'), h('ul', null, items)] : h('div', null, 'It asks for no special permissions.'),
      h('div', { class: 'btns' }, h('button', { class: 'btn', 'data-cancel': '', onclick: () => decide(false) }, 'Cancel'), h('button', { class: 'btn primary', onclick: () => decide(true) }, 'Add extension')));
    document.body.appendChild(h('div', { id: 'scrim' }, dlg));
    window.addEventListener('keydown', dlgKey, true);
    dlg.querySelector('.btn.primary').focus();
  };

  St.extInstall = function (p) {
    installing = false;
    if (p && p.ok) { msg = { text: (p.name ? '\u201c' + p.name + '\u201d' : 'The extension') + ' was added.', kind: 'ok' }; post({ cmd: 'get-settings' }); }
    else msg = { text: (p && p.error) || 'The extension could not be added.', kind: 'err' };
    St.render(true);
  };

  St.extUpdates = function (p) {
    checking = false;
    if (p && p.error) updMsg = 'Could not check: ' + p.error;
    else if (p && p.updated && p.updated.length) updMsg = 'Updated ' + p.updated.join(', ') + '.';
    else updMsg = 'Your extensions are up to date.';
    if (p && p.updated && p.updated.length) post({ cmd: 'get-settings' });
    St.render(true);
  };
})();
