/* Shared core: ipc post, DOM helper, theme, and the window.sprig handler registry.
   Classic scripts (no modules) so the pages also run from file:// in the dev harness. */
(function () {
  'use strict';
  const U = (window.SprigUI = {});

  U.post = function (msg) {
    try {
      window.ipc.postMessage(JSON.stringify(msg));
    } catch (e) {
      console.warn('ipc unavailable', msg);
    }
  };

  /* h('div', {class:'a', onclick: fn, dataset:{x:1}}, child, ...) */
  U.h = function (tag, props, ...kids) {
    const el = document.createElement(tag);
    if (props) {
      for (const k in props) {
        const v = props[k];
        if (v == null || v === false) continue;
        if (k === 'class') el.className = v;
        else if (k === 'style') {
          if (typeof v === 'string') el.style.cssText = v;
          else Object.assign(el.style, v);
        } else if (k === 'html') el.innerHTML = v;
        else if (k === 'dataset') Object.assign(el.dataset, v);
        else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v);
        else if (k === 'value' || k === 'checked' || k === 'disabled' || k === 'hidden') el[k] = v;
        else el.setAttribute(k, v === true ? '' : v);
      }
    }
    const add = (c) => {
      if (c == null || c === false) return;
      if (Array.isArray(c)) c.forEach(add);
      else el.appendChild(c.nodeType ? c : document.createTextNode(String(c)));
    };
    kids.forEach(add);
    return el;
  };

  U.esc = (s) => String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

  /* Theme: prefers-color-scheme until Rust says otherwise. */
  let themeFixed = false;
  const mq = window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  U.setTheme = function (t) {
    if (t !== 'light' && t !== 'dark') return;
    document.documentElement.dataset.theme = t;
  };
  U.theme = function (t) {
    themeFixed = true;
    U.setTheme(t);
  };
  U.setTheme(mq && mq.matches ? 'dark' : 'light');
  if (mq && mq.addEventListener) mq.addEventListener('change', (e) => { if (!themeFixed) U.setTheme(e.matches ? 'dark' : 'light'); });

  U.setAccent = function (hex) {
    if (!/^#[0-9a-f]{6}$/i.test(hex || '')) return;
    const root = document.documentElement.style;
    root.setProperty('--accent', hex);
    const n = parseInt(hex.slice(1), 16);
    const lin = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4); };
    const L = 0.2126 * lin(n >> 16) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
    root.setProperty('--on-accent', L > 0.55 ? '#000000' : '#ffffff');
  };

  /* window.sprig: handlers may be called before the page scripts finish; queue until defined. */
  const impl = {};
  const queue = [];
  window.sprig = new Proxy(impl, {
    get(t, k) {
      if (k in t) return t[k];
      if (typeof k !== 'string') return undefined;
      return (...a) => { queue.push([k, a]); };
    },
  });
  U.define = function (fns) {
    Object.assign(impl, fns);
    const q = queue.splice(0);
    for (const [k, a] of q) if (typeof impl[k] === 'function') impl[k](...a);
  };
  U.define({ theme: U.theme });

  /* Letter + stable hue for fallback avatars and group colours. */
  U.hue = function (s) {
    let n = 0;
    for (let i = 0; i < s.length; i++) n = (n * 31 + s.charCodeAt(i)) >>> 0;
    return n % 360;
  };
})();
