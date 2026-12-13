/* Curtain's element picker. An expression that returns a Promise: { selector, label } when an element
   was chosen, null when it was cancelled. Run through Runtime.evaluate with awaitPromise. */
(function () {
  'use strict';
  var KEY = Symbol.for('sprig.picker');
  if (window[KEY]) { window[KEY].cancel(); return Promise.resolve(null); }

  return new Promise(function (resolve) {
    var host = document.createElement('div');
    host.id = 'sprig-picker';
    host.style.cssText = 'all:initial;position:fixed;left:0;top:0;width:0;height:0;z-index:2147483647;pointer-events:none';
    var root = host.attachShadow({ mode: 'open' });
    var sheet = new CSSStyleSheet();
    sheet.replaceSync(
      '.box{position:fixed;box-sizing:border-box;border:2px solid #2f7de1;background:rgba(47,125,225,.18);border-radius:3px;pointer-events:none;display:none}' +
      '.tag{position:absolute;left:-2px;top:-24px;max-width:60vw;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;background:#2f7de1;color:#fff;font:12px/20px "Segoe UI",system-ui,sans-serif;padding:0 8px;border-radius:3px}' +
      '.tag.low{top:auto;bottom:-24px}' +
      '.tip{position:fixed;left:50%;bottom:18px;transform:translateX(-50%);background:#1f2123;color:#f1f1f1;font:13px/1.4 "Segoe UI",system-ui,sans-serif;padding:8px 14px;border-radius:8px;box-shadow:0 4px 18px rgba(0,0,0,.35);pointer-events:none;white-space:nowrap}');
    root.adoptedStyleSheets = [sheet];
    var box = document.createElement('div');
    box.className = 'box';
    var tag = document.createElement('div');
    tag.className = 'tag';
    box.appendChild(tag);
    var tip = document.createElement('div');
    tip.className = 'tip';
    tip.textContent = 'Click an element to hide it. Up and Down change the size of the pick. Esc cancels.';
    root.append(box, tip);
    (document.documentElement || document).appendChild(host);

    var cur = null;
    var EVENTS = ['mousedown', 'mouseup', 'click', 'auxclick', 'pointerdown', 'pointerup', 'dblclick', 'contextmenu'];

    function describe(el) {
      var s = el.localName;
      if (el.id) s += '#' + el.id;
      else if (el.classList.length) s += '.' + el.classList[0];
      return s;
    }

    function label(el) {
      var text = (el.innerText || el.getAttribute('aria-label') || el.getAttribute('alt') || '').replace(/\s+/g, ' ').trim();
      if (text.length > 48) text = text.slice(0, 47) + '\u2026';
      return text ? describe(el) + ' \u201c' + text + '\u201d' : describe(el);
    }

    function unique(s) {
      try { return document.querySelectorAll(s).length === 1; } catch (e) { return false; }
    }

    function selectorOf(el) {
      var esc = CSS.escape;
      var parts = [];
      var node = el;
      while (node && node.nodeType === 1 && node !== document.documentElement) {
        if (node.id && unique('#' + esc(node.id))) { parts.unshift('#' + esc(node.id)); break; }
        var part = node.localName;
        var classes = Array.prototype.filter.call(node.classList, function (c) { return /^[A-Za-z_][\w-]{0,40}$/.test(c) && !/\d{3,}/.test(c); }).slice(0, 2);
        part += classes.map(function (c) { return '.' + esc(c); }).join('');
        var parent = node.parentElement;
        if (parent) {
          var twins = Array.prototype.filter.call(parent.children, function (x) { return x.matches(part); });
          if (twins.length > 1) {
            var sameTag = Array.prototype.filter.call(parent.children, function (x) { return x.localName === node.localName; });
            part += ':nth-of-type(' + (sameTag.indexOf(node) + 1) + ')';
          }
        }
        parts.unshift(part);
        if (unique(parts.join(' > '))) break;
        node = parent;
      }
      var s = parts.join(' > ');
      if (document.querySelector(s) === el && unique(s)) return s;
      // Last resort: the full path from the root by position.
      var path = [];
      for (var n = el; n && n.nodeType === 1 && n !== document.documentElement; n = n.parentElement) {
        path.unshift(n.localName + ':nth-child(' + (Array.prototype.indexOf.call(n.parentElement.children, n) + 1) + ')');
      }
      return 'html > ' + path.join(' > ');
    }

    function ignorable(el) {
      return !el || el === document.documentElement || el === document.body || el === host || host.contains(el);
    }

    function show(el) {
      cur = el;
      if (ignorable(el)) { box.style.display = 'none'; return; }
      var r = el.getBoundingClientRect();
      box.style.display = 'block';
      box.style.left = r.left + 'px';
      box.style.top = r.top + 'px';
      box.style.width = r.width + 'px';
      box.style.height = r.height + 'px';
      tag.textContent = label(el);
      tag.classList.toggle('low', r.top < 28);
    }

    function stop(e) { e.preventDefault(); e.stopImmediatePropagation(); }

    function onMove(e) {
      var el = e.target;
      if (el !== cur) show(el);
    }

    function onClick(e) {
      stop(e);
      if (e.type !== 'click' || ignorable(cur)) return;
      var chosen = cur;
      var result = { selector: selectorOf(chosen), label: label(chosen) };
      finish(result);
    }

    function onKey(e) {
      if (e.key === 'Escape') { stop(e); finish(null); }
      else if (e.key === 'ArrowUp' && cur && cur.parentElement) { stop(e); show(cur.parentElement); }
      else if (e.key === 'ArrowDown' && cur && cur.firstElementChild) { stop(e); show(cur.firstElementChild); }
      else if (e.key === 'Enter' && !ignorable(cur)) { stop(e); finish({ selector: selectorOf(cur), label: label(cur) }); }
    }

    function finish(value) {
      document.removeEventListener('mousemove', onMove, true);
      document.removeEventListener('keydown', onKey, true);
      EVENTS.forEach(function (t) { document.removeEventListener(t, onClick, true); });
      host.remove();
      delete window[KEY];
      resolve(value);
    }

    document.addEventListener('mousemove', onMove, true);
    document.addEventListener('keydown', onKey, true);
    EVENTS.forEach(function (t) { document.addEventListener(t, onClick, true); });
    window[KEY] = { cancel: function () { finish(null); } };
  });
})()
