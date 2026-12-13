/* Keyboard section: list commands with their effective shortcut, record a chord on click. */
(function () {
  'use strict';
  const U = window.SprigUI;
  const St = U.settings;
  const { h } = U;

  let recording = null; // command id
  let recNote = {}; // command id -> message
  const KEYMAP = {
    Space: 'Space', Enter: 'Enter', NumpadEnter: 'Enter', Tab: 'Tab', Backspace: 'Backspace', Delete: 'Delete', Insert: 'Insert',
    Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down',
    Comma: ',', Period: '.', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Semicolon: ';', Quote: "'", Slash: '/', Backslash: '\\', Backquote: '`',
  };

  function keyName(e) {
    const c = e.code || '';
    if (/^Key[A-Z]$/.test(c)) return c.slice(3);
    if (/^Digit\d$/.test(c)) return c.slice(5);
    if (/^F\d{1,2}$/.test(c)) return c;
    if (/^Numpad\d$/.test(c)) return 'Num' + c.slice(6);
    return KEYMAP[c] || '';
  }

  /* Returns {chord} or {error} or null for a bare modifier press. */
  function chordOf(e) {
    if (['Control', 'Shift', 'Alt', 'Meta', 'AltGraph'].includes(e.key)) return null;
    const k = keyName(e);
    if (!k) return { error: 'That key cannot be used.' };
    const mods = (e.ctrlKey ? 'Ctrl+' : '') + (e.altKey ? 'Alt+' : '') + (e.shiftKey ? 'Shift+' : '') + (e.metaKey ? 'Win+' : '');
    if (!mods && !/^F\d{1,2}$/.test(k)) return { error: 'Include Ctrl, Alt or Win (function keys work alone).' };
    return { chord: mods + k };
  }

  const overrides = () => Object.assign({}, St.cfg('shortcuts') || {});

  function apply(cmd, chord) {
    const o = overrides();
    if (chord === cmd.default) delete o[cmd.id]; else o[cmd.id] = chord;
    cmd.current = chord;
    St.set('shortcuts', o);
  }

  function stopRecording() {
    recording = null;
    window.removeEventListener('keydown', onKey, true);
  }

  function onKey(e) {
    if (!recording) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === 'Escape') { stopRecording(); recNote = {}; St.render(true); return; }
    const r = chordOf(e);
    if (!r) return;
    const cmd = St.data.commands.find((c) => c.id === recording);
    if (r.error) { recNote = { [recording]: r.error }; St.render(true); return; }
    const clash = St.data.commands.find((c) => c.id !== recording && c.current && c.current.toLowerCase() === r.chord.toLowerCase());
    if (clash) { recNote = { [recording]: r.chord + ' is already used by \u201c' + clash.label + '\u201d.' }; St.render(true); return; }
    stopRecording();
    recNote = {};
    apply(cmd, r.chord);
    St.render(true);
  }

  function chordNodes(s) {
    if (!s) return [h('span', { class: 'none' }, 'None')];
    const out = [];
    s.split('+').forEach((p, i) => { if (i) out.push(h('span', { style: 'color:var(--faint)' }, '+')); out.push(h('kbd', null, p)); });
    return out;
  }

  function cmdRow(cmd) {
    const changed = cmd.current !== cmd.default;
    return {
      label: cmd.label, kw: 'shortcut keys hotkey ' + (cmd.current || '') + ' ' + cmd.id, mark: changed,
      custom: () => {
        const rec = recording === cmd.id;
        const btn = h('button', { class: 'keybtn' + (rec ? ' rec' : ''), title: 'Click, then press the new keys', onclick: () => {
          if (rec) { stopRecording(); St.render(true); return; }
          if (recording) stopRecording();
          recording = cmd.id;
          recNote = {};
          window.addEventListener('keydown', onKey, true);
          St.render(true);
        } }, rec ? 'Press keys\u2026 (Esc cancels)' : chordNodes(cmd.current));
        const reset = changed ? h('button', { class: 'btn small', onclick: () => { apply(cmd, cmd.default); St.render(true); } }, 'Reset') : null;
        const note = recNote[cmd.id];
        return [
          h('div', { class: 'text' }, h('div', { class: 'label' }, cmd.label, changed ? h('span', { class: 'changed', title: 'Changed from default' }) : null),
            note ? h('div', { class: 'status err' }, note) : null),
          h('div', { class: 'ctl' }, reset, btn),
        ];
      },
    };
  }

  St.onRevert = Object.assign(St.onRevert || {}, {
    shortcuts: () => { const o = overrides(); (St.data.commands || []).forEach((c) => { c.current = o[c.id] || c.default; }); },
  });

  St.addSection({
    id: 'keyboard', label: 'Keyboard',
    rows: () => {
      const cmds = St.data.commands || [];
      const any = cmds.some((c) => c.current !== c.default);
      const head = {
        label: 'Keyboard shortcuts', desc: 'Click a shortcut, then press the keys you want. Only changes are stored.', kw: 'keys hotkeys reset',
        key: 'shortcuts',
        ctl: () => h('button', { class: 'btn small', disabled: !any, onclick: () => {
          cmds.forEach((c) => { c.current = c.default; });
          St.set('shortcuts', {});
          St.render(true);
        } }, 'Reset all'),
      };
      return [head, ...cmds.map(cmdRow)];
    },
  });
})();
