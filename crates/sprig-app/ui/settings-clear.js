/* Clear browsing data: a time range and what to clear, as in Chrome. Opened from Settings > Privacy. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, post } = U;

  const RANGES = [['hour', 'Last hour'], ['day', 'Last 24 hours'], ['week', 'Last 7 days'], ['month', 'Last 4 weeks'], ['all', 'All time']];
  const KINDS = [
    ['history', 'Browsing history', 'Addresses you visited, and the suggestions made from them.'],
    ['downloads', 'Download history', 'The list of downloads. The downloaded files stay.'],
    ['cookies', 'Cookies and other site data', 'Signs you out of most sites.'],
    ['cache', 'Cached images and files', 'Pages load slower the next time you visit them.'],
    ['site_cache', 'Site offline caches', 'Offline copies and service workers that sites such as Teams and WhatsApp keep. You stay signed in.'],
    ['autofill', 'Passwords and autofill form data', 'Saved form entries and passwords.'],
  ];
  // Chrome's defaults: the last 24 hours of history, cookies and cache.
  const choice = { range: 'day', kinds: { history: true, downloads: false, cookies: true, cache: true, autofill: false, site_cache: false } };
  let note = '';

  function closeDialog() {
    const s = document.getElementById('scrim');
    if (s) s.remove();
    window.removeEventListener('keydown', onKey, true);
  }
  function onKey(e) {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    closeDialog();
  }

  function open() {
    closeDialog();
    const range = h('select', { class: 'select', 'aria-label': 'Time range' }, RANGES.map(([v, t]) => h('option', { value: v }, t)));
    range.value = choice.range;
    range.addEventListener('change', () => { choice.range = range.value; });
    const clearBtn = h('button', { class: 'btn primary' }, 'Clear data');
    const sync = () => { clearBtn.disabled = !Object.values(choice.kinds).some(Boolean); };
    const boxes = KINDS.map(([key, label, desc]) => {
      const box = h('input', { type: 'checkbox', checked: choice.kinds[key] });
      box.addEventListener('change', () => { choice.kinds[key] = box.checked; sync(); });
      return h('label', { class: 'check' }, box, h('span', null, h('b', null, label), h('small', null, desc)));
    });
    clearBtn.addEventListener('click', () => {
      clearBtn.disabled = true;
      clearBtn.textContent = 'Clearing\u2026';
      post({ cmd: 'clear-data', range: choice.range, kinds: choice.kinds });
    });
    const dlg = h('div', { class: 'dialog clear', role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Clear browsing data' },
      h('h4', null, 'Clear browsing data'),
      h('div', { class: 'sub' }, 'From every space in this profile.'),
      h('div', { class: 'range' }, h('span', null, 'Time range'), range),
      boxes,
      h('div', { class: 'btns' }, h('button', { class: 'btn', onclick: closeDialog }, 'Cancel'), clearBtn));
    document.body.appendChild(h('div', { id: 'scrim', onclick: (e) => { if (e.target.id === 'scrim') closeDialog(); } }, dlg));
    window.addEventListener('keydown', onKey, true);
    sync();
    clearBtn.focus();
  }

  U.define({
    clearDone(p) {
      closeDialog();
      if (!p || !p.ok) note = (p && p.error) || 'The data could not be cleared.';
      else if (p.spaces_later) note = 'Cleared. Spaces with no open page are cleared when you next open them.';
      else note = 'Cleared.';
      St.render(true);
    },
  });

  St.clearDataRow = () => ({
    label: 'Clear browsing data',
    desc: note || 'History, cookies, cached images and files, and more, from the last hour up to all time.',
    kw: 'clear delete browsing data history cookies cache images files passwords autofill downloads offline service workers cache storage',
    ctl: () => h('button', { class: 'btn', onclick: open }, 'Clear data\u2026'),
  });
})();
