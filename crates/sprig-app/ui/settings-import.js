/* Import block of the Browsing section: detected browsers with counts, an Import button, a result line. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  const imp = { sources: null, asked: false, busy: null, note: '', errors: [], cap: 0 };
  const num = (n) => Number(n).toLocaleString('en-US');
  const count = (n, one, many) => num(n) + ' ' + (n === 1 ? one : many);
  const KW = 'import bookmarks history chrome edge brave vivaldi opera migrate switch';

  function scan() {
    imp.sources = null;
    imp.asked = true;
    post({ cmd: 'import-scan' });
  }

  function run(id) {
    imp.busy = id || '*';
    imp.note = '';
    imp.errors = [];
    St.render(true);
    post({ cmd: 'import-run', id: id || null });
  }

  function detail(s) {
    const parts = [count(s.bookmarks, 'bookmark', 'bookmarks'), count(s.history, 'history entry', 'history entries')];
    let text = parts.join(', ');
    if (s.error) text += '. History could not be read: ' + s.error;
    return text;
  }

  function importBtn(id, label) {
    const busy = imp.busy != null;
    return h('button', { class: 'btn small primary', disabled: busy, onclick: () => run(id) }, imp.busy === (id || '*') ? 'Importing\u2026' : label);
  }

  St.importRows = function () {
    // Looking for profiles reads their files, so it waits until the Browsing section is on screen.
    if (!imp.asked && St.section === 'browsing' && !St.query) scan();
    const rows = [{ heading: 'Import' }];
    const list = imp.sources || [];
    rows.push({
      label: 'Import from another browser',
      desc: imp.sources === null
        ? 'Looking for Chrome, Edge, Brave, Vivaldi and Opera on this PC.'
        : 'Copies bookmarks and history from Chrome, Edge, Brave, Vivaldi and Opera. Passwords are not imported. Sprig keeps up to '
          + num(imp.cap || 5000) + ' history entries, most visited and most recent first.',
      kw: KW,
      ctl: () => [
        h('button', { class: 'btn small', disabled: imp.busy != null || imp.sources === null, onclick: scan }, 'Scan again'),
        list.length > 1 ? importBtn(null, 'Import all') : null,
      ],
    });
    if (imp.sources !== null && !list.length) {
      rows.push({ label: 'No other browsers found', desc: 'Sprig looked for Chrome, Edge, Brave, Vivaldi and Opera profiles under your user folder.', kw: KW });
    }
    for (const s of list) rows.push({ label: s.label, desc: detail(s), kw: KW + ' ' + s.id, ctl: () => importBtn(s.id, 'Import') });
    if (imp.note) {
      rows.push({
        label: imp.note,
        desc: imp.errors.length ? imp.errors.join(' ') : 'Imported pages now show up in address suggestions.',
        kw: KW + ' result',
      });
    }
    return rows;
  };

  U.define({
    importScan(p) {
      imp.sources = (p && p.sources) || [];
      imp.cap = (p && p.history_cap) || 0;
      St.render(false);
    },
    importDone(p) {
      imp.busy = null;
      imp.note = (p && p.message) || '';
      imp.errors = (p && p.errors) || [];
      St.render(true);
    },
  });
})();
