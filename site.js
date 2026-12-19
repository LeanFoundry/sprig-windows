(function () {
  var root = document.documentElement;
  var btn = document.querySelector('.theme');
  var metas = document.querySelectorAll('meta[name="theme-color"]');
  var BG = { light: '#FAFAF7', dark: '#0F172A' };
  var ORDER = ['auto', 'light', 'dark'];
  var LABEL = { auto: 'Auto', light: 'Light', dark: 'Dark' };

  function current() {
    var t = root.dataset.theme;
    return t === 'light' || t === 'dark' ? t : 'auto';
  }

  function paint(state) {
    btn.querySelector('.theme-label').textContent = LABEL[state];
    for (var i = 0; i < metas.length; i++) {
      metas[i].setAttribute('content', state === 'auto' ? metas[i].dataset.auto : BG[state]);
    }
  }

  if (btn) {
    btn.hidden = false;
    paint(current());
    btn.addEventListener('click', function () {
      var next = ORDER[(ORDER.indexOf(current()) + 1) % ORDER.length];
      if (next === 'auto') delete root.dataset.theme;
      else root.dataset.theme = next;
      try {
        if (next === 'auto') localStorage.removeItem('sprig-theme');
        else localStorage.setItem('sprig-theme', next);
      } catch (e) {}
      paint(next);
    });
  }

  /* Light up keycaps while the visitor presses the matching keys. */
  var caps = document.querySelectorAll('kbd');
  if (!caps.length) return;
  var tryHint = document.querySelector('.try');
  if (tryHint) tryHint.hidden = false;

  var down = {};
  var NAMES = { Control: 'Ctrl', Alt: 'Alt', Shift: 'Shift', Tab: 'Tab', Comma: ',', Equal: '=', Minus: '-' };

  function name(e) {
    var c = e.code || '';
    if (/^Key[A-Z]$/.test(c)) return c.slice(3);
    if (/^Digit\d$/.test(c)) return c.slice(5);
    if (/^F\d+$/.test(c)) return c;
    if (/^(Control|Alt|Shift)(Left|Right)$/.test(c)) return NAMES[c.replace(/(Left|Right)$/, '')];
    return NAMES[c] || '';
  }

  function render() {
    var i, j, cap, group, all;
    for (i = 0; i < caps.length; i++) {
      caps[i].classList.toggle('down', !!down[caps[i].textContent]);
    }
    var rows = document.querySelectorAll('#keys .rows > div');
    for (i = 0; i < rows.length; i++) {
      var groups = rows[i].querySelectorAll('.k');
      var hit = false;
      for (j = 0; j < groups.length; j++) {
        var keys = groups[j].querySelectorAll('kbd');
        all = true;
        for (var n = 0; n < keys.length; n++) {
          if (!down[keys[n].textContent]) { all = false; break; }
        }
        /* ranges such as 1..8 match when the modifier and either end are held */
        if (!all && groups[j].querySelector('.to')) {
          var m = groups[j].querySelector('kbd');
          var held = down[m.textContent];
          var ends = groups[j].querySelectorAll('kbd:not(:first-child)');
          var lo = +ends[0].textContent, hi = +ends[ends.length - 1].textContent, any = false;
          for (var d = lo; d <= hi; d++) if (down[String(d)]) any = true;
          all = held && any;
        }
        /* a combo is hit only when no other modifier is held (Ctrl+T is not Ctrl+Shift+T) */
        var mods = ['Ctrl', 'Alt', 'Shift'];
        for (var q = 0; q < mods.length && all; q++) {
          var inGroup = false;
          for (var w = 0; w < groups[j].children.length; w++) {
            if (groups[j].children[w].textContent === mods[q]) inGroup = true;
          }
          if (!!down[mods[q]] !== inGroup) all = false;
        }
        if (all) hit = true;
      }
      rows[i].classList.toggle('hit', hit);
    }
  }

  document.addEventListener('keydown', function (e) {
    var k = name(e);
    if (k) { down[k] = true; render(); }
  });
  document.addEventListener('keyup', function (e) {
    var k = name(e);
    if (k) { delete down[k]; render(); }
  });
  window.addEventListener('blur', function () { down = {}; render(); });
})();
