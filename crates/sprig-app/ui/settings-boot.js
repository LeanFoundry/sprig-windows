/* Settings page boot: skeleton, window.sprig handlers, deep link, first request. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  function boot() {
    const find = h('input', { id: 'find', type: 'search', placeholder: 'Search settings', 'aria-label': 'Search settings', autocomplete: 'off', spellcheck: 'false' });
    find.addEventListener('input', () => { St.query = find.value; St.render(true); });
    find.addEventListener('keydown', (e) => { if (e.key === 'Escape' && find.value) { find.value = ''; St.query = ''; St.render(true); } });
    const nav = h('div', { id: 'nav', role: 'navigation' }, St.sections.map((s) => h('button', { dataset: { id: s.id }, onclick: () => St.select(s.id) }, s.label)));
    document.body.append(h('div', { id: 'app' },
      h('aside', { id: 'side' }, h('h1', null, 'Settings'), find, nav),
      h('main', { id: 'main' }, h('div', { id: 'pane' }))));

    document.getElementById('pane').addEventListener('focusout', () => setTimeout(() => { if (St.deferred) St.render(false); }, 0));

    // Rust may call these before get-settings returns; U.define replays queued calls.
    U.define({
      settings(p) {
        p = p || {};
        St.data = Object.assign({ settings: {}, spaces: [], extensions: [], apps: [], commands: [], version: '', webview_version: '', data_dir: '' }, p);
        St.pending = {};
        St.render(false);
      },
      settingsSaved: (p) => St.saved(p),
      extInstall: (p) => St.extInstall(p),
      extConfirm: (p) => St.extConfirm(p),
      extUpdates: (p) => St.extUpdates(p),
    });

    const fromHash = () => { const id = location.hash.slice(1); if (St.sections.some((s) => s.id === id)) { St.section = id; St.render(true); } };
    window.addEventListener('hashchange', fromHash);
    fromHash();
    St.render(true);
    post({ cmd: 'get-settings' });
  }

  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', boot);
  else boot();
})();
