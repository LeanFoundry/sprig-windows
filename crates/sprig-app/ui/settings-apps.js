/* Apps section: the sites installed as apps, each opening in its own window. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h, icon, post } = U;

  const EMPTY = 'Install a site as an app from the menu on its page. An app opens in its own window and can be pinned to the taskbar.';
  const KW = 'app apps web app install window taskbar pin start menu shortcut';

  let renaming = null; // id of the app whose name is being edited
  let renameInput = null;

  const apps = () => St.data.apps || [];

  /* The icon Rust read from the app's PNG; the globe stands in when there is none or it fails to load. */
  function appIcon(a) {
    const box = h('div', { class: 'app-ico' });
    const globe = () => { box.innerHTML = icon('globe', 32); };
    if (a.icon) box.appendChild(h('img', { src: a.icon, alt: '', onerror: globe }));
    else globe();
    return box;
  }

  function startRename(id) {
    renaming = id;
    St.render(true);
    if (renameInput) { renameInput.focus(); renameInput.select(); }
  }

  function endRename() {
    renaming = null;
    renameInput = null;
    St.render(true);
  }

  function renameField(a) {
    const input = h('input', { class: 'input', value: a.name, maxlength: '80', spellcheck: 'false', 'aria-label': 'App name' });
    const save = () => {
      const n = input.value.trim();
      if (!n) { input.focus(); return; }
      if (n !== a.name) {
        post({ cmd: 'app-rename', id: a.id, name: n });
        a.name = n;
        St.refreshSoon();
      }
      endRename();
    };
    input.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') { e.preventDefault(); save(); }
      if (e.key === 'Escape') { e.preventDefault(); endRename(); }
    });
    renameInput = input;
    return { input, btns: [h('button', { class: 'btn small primary', onclick: save }, 'Save'), h('button', { class: 'btn small', onclick: endRename }, 'Cancel')] };
  }

  function appRow(a) {
    return {
      label: a.name, desc: a.url, kw: KW,
      custom: () => {
        const edit = renaming === a.id ? renameField(a) : null;
        const remove = St.confirmBtn('Remove', 'Remove app?', () => {
          post({ cmd: 'app-remove', id: a.id });
          St.data.apps = apps().filter((x) => x.id !== a.id);
          if (renaming === a.id) renaming = null;
          St.render(true);
          St.refreshSoon();
        });
        return h('div', { class: 'edit-row app-row' },
          appIcon(a),
          h('div', { class: 'app-main' },
            edit ? edit.input : h('div', { class: 'app-name' }, a.name),
            h('div', { class: 'app-url sel-text' }, a.url)),
          edit ? edit.btns : [
            h('button', { class: 'btn small', onclick: () => post({ cmd: 'app-open', id: a.id }) }, 'Open'),
            h('button', { class: 'btn small', onclick: () => startRename(a.id) }, 'Rename'),
            h('button', { class: 'btn small', onclick: () => post({ cmd: 'app-shortcut', id: a.id }) }, 'Create shortcut'),
            remove,
          ]);
      },
    };
  }

  St.addSection({
    id: 'apps', label: 'Apps',
    rows: () => {
      const list = apps();
      if (!list.length) return [{ label: 'No apps installed.', desc: EMPTY, kw: KW, custom: () => h('div', { class: 'empty', style: 'width:100%;padding:8px' }, EMPTY) }];
      return list.map(appRow);
    },
  });
})();
