/* General, Appearance, Tabs, Browsing, Spaces, Profiles, Privacy, About. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  St.refreshSoon = () => setTimeout(() => post({ cmd: 'get-settings' }), 150);

  /* A button that asks again before doing something destructive. */
  function confirmBtn(label, confirmLabel, fn, o) {
    o = o || {};
    const b = h('button', { class: 'btn small danger', disabled: !!o.disabled }, label);
    let t = null;
    b.addEventListener('click', () => {
      if (b.dataset.armed) { clearTimeout(t); delete b.dataset.armed; b.textContent = label; fn(); return; }
      b.dataset.armed = '1';
      b.textContent = confirmLabel;
      t = setTimeout(() => { delete b.dataset.armed; b.textContent = label; }, 3500);
    });
    b.addEventListener('blur', () => { if (b.dataset.armed) { clearTimeout(t); delete b.dataset.armed; b.textContent = label; } });
    return b;
  }
  St.confirmBtn = confirmBtn;

  /* ---- General ---- */
  const PRESETS = [
    ['Google', 'https://www.google.com/search?q=%s'],
    ['DuckDuckGo', 'https://duckduckgo.com/?q=%s'],
    ['Bing', 'https://www.bing.com/search?q=%s'],
    ['Brave Search', 'https://search.brave.com/search?q=%s'],
    ['Startpage', 'https://www.startpage.com/do/search?q=%s'],
  ];

  function searchCtl() {
    const cur = St.cfg('search_url') || '';
    const input = St.textCtl('search_url', {
      label: 'Search address', mono: true, placeholder: 'https://example.com/search?q=%s',
      validate: (v) => (!/^https?:\/\/\S+$/i.test(v) ? 'Enter a web address starting with http:// or https://.' : !v.includes('%s') ? 'The address must contain %s where the search text goes.' : ''),
    });
    const sel = h('select', { class: 'select', 'aria-label': 'Search engine' },
      PRESETS.map(([n, u]) => h('option', { value: u }, n)), h('option', { value: '' }, 'Custom'));
    sel.value = PRESETS.some(([, u]) => u === cur) ? cur : '';
    sel.addEventListener('change', () => {
      if (!sel.value) { input.focus(); input.select(); return; }
      input.value = sel.value;
      input.classList.remove('invalid');
      St.set('search_url', sel.value);
    });
    input.addEventListener('input', () => { if (sel.value && input.value !== sel.value) sel.value = ''; });
    return h('div', { class: 'preset-line' }, sel, input);
  }

  /* The button registers this copy of Sprig with Windows and opens Settings > Default apps,
     where the user makes the choice; Windows does not let programs make it themselves. */
  function defaultBrowserRow() {
    const s = St.data.default_browser || {};
    const desc = s.default && s.here
      ? 'Sprig opens the links you click in other apps.'
      : s.default
        ? 'Links open in another copy of Sprig. Use this one instead in Windows Settings.'
        : 'Links you click in other apps open in another browser. Windows Settings opens on Sprig\u2019s page, where you can choose it.';
    return {
      label: 'Default browser', desc, kw: 'default browser links open windows settings associate http',
      ctl: () => (s.default && s.here ? null : h('button', { class: 'btn small', onclick: () => post({ cmd: 'default-browser' }) }, s.default ? 'Use this copy' : 'Make default')),
    };
  }

  St.addSection({
    id: 'general', label: 'General',
    rows: () => [
      defaultBrowserRow(),
      { label: 'Search engine', desc: 'Used when you type something that is not an address. %s is replaced by what you typed.', kw: 'search url default provider', key: 'search_url', block: true, ctl: searchCtl },
      { label: 'Restore tabs on start', desc: 'Open the tabs that were open when you last closed Sprig.', kw: 'session startup reopen', key: 'restore_session', ctl: () => St.switchCtl('restore_session', 'Restore tabs on start') },
      { label: 'Check spelling', desc: 'Underline misspelled words in text fields on web pages.', kw: 'spell spelling spellcheck typo underline red', key: 'spellcheck', ctl: () => St.switchCtl('spellcheck', 'Check spelling') },
    ],
  });

  /* ---- Appearance ---- */
  St.addSection({
    id: 'appearance', label: 'Appearance',
    rows: () => [
      { label: 'Theme', desc: 'System follows Windows.', kw: 'dark light mode colour color', key: 'theme', ctl: () => St.segCtl('theme', [['system', 'System'], ['light', 'Light'], ['dark', 'Dark']]) },
    ],
  });

  /* ---- Tabs ---- */
  St.addSection({
    id: 'tabs', label: 'Tabs',
    rows: () => [
      {
        label: 'Put inactive tabs to sleep', desc: 'A sleeping tab frees its memory and reloads when you open it. Pinned tabs and tabs playing audio stay awake.', kw: 'sleep suspend memory discard', key: 'tab_sleep_minutes',
        ctl: () => St.selectCtl('tab_sleep_minutes', [[0, 'Never'], [5, 'After 5 minutes'], [10, 'After 10 minutes'], [15, 'After 15 minutes'], [30, 'After 30 minutes'], [60, 'After 1 hour'], [180, 'After 3 hours']], 'Tab sleep'),
      },
    ],
  });

  /* ---- Browsing: site search ---- */
  function siteList() { return (St.cfg('site_search') || []).map((s) => ({ keyword: s.keyword, url: s.url })); }

  function checkEntry(kw, url, list, skip) {
    if (!kw) return 'Enter a keyword.';
    if (/\s/.test(kw)) return 'A keyword cannot contain spaces.';
    if (list.some((s, i) => i !== skip && s.keyword.toLowerCase() === kw.toLowerCase())) return 'The keyword \u201c' + kw + '\u201d is already used.';
    if (!/^https?:\/\/\S+$/i.test(url)) return 'The address must start with http:// or https://.';
    if (!url.includes('%s')) return 'The address must contain %s where the search text goes.';
    return '';
  }

  function siteRow(entry, i) {
    const kw = h('input', { class: 'input kw mono', value: entry.keyword, 'aria-label': 'Keyword', spellcheck: 'false' });
    const url = h('input', { class: 'input url mono', value: entry.url, 'aria-label': 'Address', spellcheck: 'false' });
    const commit = () => {
      const list = siteList();
      const k = kw.value.trim(), u = url.value.trim();
      const bad = checkEntry(k, u, list, i);
      kw.classList.toggle('invalid', !!bad && !k);
      url.classList.toggle('invalid', !!bad && !!k);
      if (bad) { St.errors.site_search = bad; document.querySelectorAll('.status[data-key="site_search"]').forEach((e) => { e.textContent = bad; e.className = 'status err'; }); return; }
      if (k === entry.keyword && u === entry.url) return;
      list[i] = { keyword: k, url: u };
      St.set('site_search', list);
    };
    [kw, url].forEach((el) => {
      el.addEventListener('change', commit);
      el.addEventListener('keydown', (e) => { if (e.key === 'Enter') el.blur(); });
    });
    const del = h('button', { class: 'btn small', title: 'Remove', onclick: () => { const l = siteList(); l.splice(i, 1); St.set('site_search', l); St.render(true); } }, 'Remove');
    return { custom: () => h('div', { class: 'edit-row' }, kw, url, del), label: entry.keyword, desc: entry.url, kw: 'site search keyword' };
  }

  function siteAddRow() {
    const kw = h('input', { class: 'input kw mono', placeholder: 'keyword', 'aria-label': 'New keyword', spellcheck: 'false' });
    const url = h('input', { class: 'input url mono', placeholder: 'https://example.com/search?q=%s', 'aria-label': 'New address', spellcheck: 'false' });
    const msg = h('div', { class: 'status err' });
    const add = () => {
      const list = siteList();
      const bad = checkEntry(kw.value.trim(), url.value.trim(), list, -1);
      msg.textContent = bad;
      if (bad) return;
      list.push({ keyword: kw.value.trim(), url: url.value.trim() });
      St.set('site_search', list);
      St.render(true);
    };
    [kw, url].forEach((el) => el.addEventListener('keydown', (e) => { if (e.key === 'Enter') add(); }));
    return { label: 'Add site search', kw: 'site search keyword add', custom: () => h('div', { style: 'width:100%' }, h('div', { class: 'edit-row' }, kw, url, h('button', { class: 'btn small primary', onclick: add }, 'Add')), msg) };
  }

  St.addSection({
    id: 'browsing', label: 'Browsing',
    rows: () => [
      { label: 'Site search', desc: 'Type a keyword, a space, then your search in the address field to search that site directly. %s is replaced by the search text.', kw: 'keyword shortcut search engines', key: 'site_search' },
      ...siteList().map(siteRow),
      siteAddRow(),
      ...St.importRows(),
    ],
  });

  /* ---- Spaces ---- */
  function spaceRow(sp, i) {
    const input = h('input', { class: 'input grow', value: sp.name, 'aria-label': 'Space name' });
    input.addEventListener('change', () => {
      const n = input.value.trim();
      if (!n) { input.value = sp.name; return; }
      if (n === sp.name) return;
      St.data.spaces[i].name = n;
      post({ cmd: 'space-rename', index: i, name: n });
    });
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') input.blur(); if (e.key === 'Escape') { input.value = sp.name; input.blur(); } });
    const rm = confirmBtn('Remove', 'Remove space?', () => { post({ cmd: 'space-remove', index: i }); St.data.spaces.splice(i, 1); St.render(true); St.refreshSoon(); }, { disabled: St.data.spaces.length < 2 });
    return { label: sp.name, kw: 'space workspace rename remove', custom: () => h('div', { class: 'edit-row' }, input, rm) };
  }

  function spaceAddRow() {
    const input = h('input', { class: 'input grow', placeholder: 'New space name', 'aria-label': 'New space name' });
    const add = () => {
      const n = input.value.trim();
      if (!n) return;
      post({ cmd: 'space-add', name: n });
      St.data.spaces.push({ name: n });
      St.render(true);
      St.refreshSoon();
    };
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') add(); });
    return { label: 'Add space', kw: 'space workspace new', custom: () => h('div', { class: 'edit-row' }, input, h('button', { class: 'btn small primary', onclick: add }, 'Add')) };
  }

  St.addSection({
    id: 'spaces', label: 'Spaces',
    rows: () => [
      { label: 'Spaces', desc: 'Each space keeps its own tabs. The space switcher appears in the tab row once you have two or more.', kw: 'workspace' },
      ...St.data.spaces.map(spaceRow),
      spaceAddRow(),
    ],
  });

  /* ---- Profiles ---- */
  function profileRow(name) {
    const here = name === St.data.profile;
    const open = h('button', { class: 'btn small', onclick: () => post({ cmd: 'profile-open', name }) }, here ? 'This window' : 'Open');
    open.disabled = here;
    const rm = confirmBtn('Remove', 'Delete all its data?', () => post({ cmd: 'profile-remove', name }), { disabled: here || name === 'Default' });
    return { label: name, kw: 'profile person account', custom: () => h('div', { class: 'edit-row' }, h('span', { class: 'grow' }, name), open, rm) };
  }

  function profileAddRow() {
    const input = h('input', { class: 'input grow', placeholder: 'New profile name', 'aria-label': 'New profile name', maxlength: '40' });
    const add = () => { const n = input.value.trim(); if (n) post({ cmd: 'profile-add', name: n }); };
    input.addEventListener('keydown', (e) => { if (e.key === 'Enter') add(); });
    return { label: 'Add profile', kw: 'profile new person', key: 'profiles', custom: () => h('div', { class: 'edit-row' }, input, h('button', { class: 'btn small primary', onclick: add }, 'Add')) };
  }

  St.addSection({
    id: 'profiles', label: 'Profiles',
    rows: () => [
      { label: 'Profiles', desc: 'Each profile has its own settings, history, extensions and logins, and opens in its own window.', kw: 'person account' },
      ...(St.data.profiles || ['Default']).map(profileRow),
      profileAddRow(),
    ],
  });

  /* Hidden elements (Curtain) and dark pages (Dusk), both kept per site. */
  const tools = () => St.data.page_tools || { hidden: {}, dusk: [] };

  function hiddenRows() {
    const hosts = Object.keys(tools().hidden).sort();
    const total = hosts.reduce((n, host) => n + tools().hidden[host].length, 0);
    const rows = [{
      label: 'Hidden elements',
      desc: total ? 'Parts of pages you chose to hide with \u201cHide an element\u201d in the menu. Remove one to bring it back.' : 'Nothing is hidden. Use \u201cHide an element\u201d in the menu to take a part off a page and keep it off.',
      kw: 'curtain hide element remove page cookie banner',
    }];
    hosts.forEach((host) => {
      rows.push({ heading: host });
      tools().hidden[host].forEach((v) => {
        const remove = h('button', { class: 'btn small', dataset: { host, selector: v.selector }, onclick: () => {
          post({ cmd: 'curtain-remove', host, selector: v.selector });
          const t = tools();
          t.hidden[host] = t.hidden[host].filter((x) => x.selector !== v.selector);
          if (!t.hidden[host].length) delete t.hidden[host];
          St.render(true);
        } }, 'Remove');
        rows.push({ label: v.label || v.selector, desc: v.selector, kw: 'hidden element curtain ' + host, ctl: () => remove });
      });
    });
    return rows;
  }

  function duskRows() {
    const sites = (tools().dusk || []).slice().sort();
    const rows = [{
      label: 'Dark pages',
      desc: sites.length ? 'Sites you turned dark pages on for. A page that is already dark is left alone.' : 'No site has dark pages on. Use \u201cDark page on this site\u201d in the menu.',
      kw: 'dusk dark mode night invert site',
    }];
    sites.forEach((host) => {
      const off = h('button', { class: 'btn small', dataset: { host, dusk: 'off' }, onclick: () => {
        post({ cmd: 'dusk-set', host, on: false });
        const t = tools();
        t.dusk = t.dusk.filter((x) => x !== host);
        St.render(true);
      } }, 'Turn off');
      rows.push({ label: host, kw: 'dark pages dusk ' + host, ctl: () => off });
    });
    return rows;
  }

  /* ---- Privacy ---- */
  St.addSection({
    id: 'privacy', label: 'Privacy',
    rows: () => [
      { label: 'Remove tracking from copied links', desc: 'Strips tracking parameters such as utm_source when you copy a link.', kw: 'clean url strip tracking utm copy', key: 'strip_tracking_on_copy', ctl: () => St.switchCtl('strip_tracking_on_copy', 'Remove tracking from copied links') },
      St.clearDataRow(),
      ...hiddenRows(),
      ...duskRows(),
    ],
  });

  /* ---- About ---- */
  St.addSection({
    id: 'about', label: 'About',
    rows: () => {
      const d = St.data;
      return [
        { label: 'Sprig', desc: d.version ? 'Version ' + d.version : '', kw: 'version' },
        { label: 'WebView2 runtime', desc: d.webview_version || 'Unknown', kw: 'engine chromium edge' },
        {
          label: 'Data folder', desc: d.data_dir || 'Unknown', kw: 'profile path directory',
          ctl: () => (d.data_dir ? h('button', { class: 'btn small', onclick: () => post({ cmd: 'open-data-folder' }) }, 'Open') : null),
        },
      ];
    },
  });
})();
