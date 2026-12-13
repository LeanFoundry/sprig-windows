/* Dusk, Curtain, the autoplay block and spell check. Runs at document creation in every frame, and
   again on live pages when the rules change. Called as (function (rules) {...})(rules) with
   rules = { dusk: [host], hidden: { host: [selector] }, noautoplay: bool, spellcheck: bool }. */
(function (rules) {
  'use strict';
  var KEY = Symbol.for('sprig.tools');
  if (!/^https?:$/.test(location.protocol)) return;

  var state = window[KEY];
  if (!state) {
    state = window[KEY] = create();
  }
  state.apply(rules);

  function create() {
    var hideSheet = new CSSStyleSheet();
    var duskSheet = new CSSStyleSheet();
    var cur = { dusk: false, hidden: [] };
    var measured = false;
    var darkAlready = false;

    function install() {
      try {
        document.adoptedStyleSheets = Array.from(document.adoptedStyleSheets).concat([hideSheet, duskSheet]);
      } catch (e) { /* the page took the property away */ }
    }
    install();

    function hostOf() {
      var h = location.hostname.toLowerCase();
      return h.indexOf('www.') === 0 ? h.slice(4) : h;
    }

    function parse(color) {
      var m = /rgba?\(([^)]+)\)/.exec(color || '');
      if (!m) return null;
      var p = m[1].split(/[ ,\/]+/).filter(Boolean).map(Number);
      return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 };
    }
    function luma(c) { return (0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b) / 255; }

    /* True when the page paints a dark canvas by itself. Colours are read from computed styles,
       which the filter never changes. */
    function pageIsDark() {
      var root = document.documentElement;
      if (!root) return false;
      var els = [root, document.body];
      for (var i = 0; i < els.length; i++) {
        if (!els[i]) continue;
        var c = parse(getComputedStyle(els[i]).backgroundColor);
        if (c && c.a > 0.5) return luma(c) < 0.4;
      }
      var scheme = (getComputedStyle(root).colorScheme || '').toLowerCase();
      var prefersDark = window.matchMedia && matchMedia('(prefers-color-scheme: dark)').matches;
      if (/\bdark\b/.test(scheme) && (!/\blight\b/.test(scheme) || prefersDark)) return true;
      return false;
    }

    var FILTER = 'invert(1) hue-rotate(180deg)';
    function paintDusk() {
      var on = cur.dusk && window === window.top && !darkAlready;
      duskSheet.replaceSync(on
        ? ':root{filter:' + FILTER + ' !important}' +
          'img,picture,video,canvas,embed,object{filter:' + FILTER + ' !important}'
        : '');
    }

    function measure() {
      if (!cur.dusk || window !== window.top) return;
      var dark = pageIsDark();
      if (dark !== darkAlready) { darkAlready = dark; paintDusk(); }
    }

    function watch() {
      if (measured) return;
      measured = true;
      if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', measure);
      window.addEventListener('load', measure);
      if (window.matchMedia) {
        try { matchMedia('(prefers-color-scheme: dark)').addEventListener('change', measure); } catch (e) { /* old engine */ }
      }
    }

    function paintHidden() {
      hideSheet.replaceSync('');
      cur.hidden.forEach(function (sel) {
        try { hideSheet.insertRule(sel + '{display:none !important}', hideSheet.cssRules.length); } catch (e) { /* unparsable selector */ }
      });
    }
    /* Autoplay block: audio and video start only after the user acts on the page. A play() call or
       an autoplay attribute without a recent click or key press is paused at once. A clip the user
       started may then play again by itself (after seeking, buffering or the next item). */
    var media = { block: false, started: new WeakSet() };
    (function installMedia() {
      var proto = HTMLMediaElement.prototype;
      var play = proto.play;
      var active = function () { return !!(navigator.userActivation && navigator.userActivation.isActive); };
      var allowed = function (m) { return !media.block || media.started.has(m) || active(); };
      proto.play = function () {
        if (!allowed(this)) {
          this.pause();
          return Promise.reject(new DOMException('Autoplay is turned off in Sprig.', 'NotAllowedError'));
        }
        media.started.add(this);
        return play.apply(this, arguments);
      };
      // Catches the autoplay attribute, which starts playback without calling play().
      document.addEventListener('play', function (e) {
        var m = e.target;
        if (!(m instanceof HTMLMediaElement)) return;
        if (allowed(m)) media.started.add(m); else m.pause();
      }, true);
    })();

    /* Spell check. Off sets spellcheck=false on <html>, which fields inherit, and on each field
       that asks for it explicitly when it gets focus. On again undoes both. */
    var spell = { off: false, changed: new Set() };
    function paintSpell() {
      var root = document.documentElement;
      if (!root) return;
      if (spell.off) {
        root.spellcheck = false;
      } else {
        root.removeAttribute('spellcheck');
        spell.changed.forEach(function (el) { el.spellcheck = true; });
        spell.changed.clear();
      }
    }
    document.addEventListener('focusin', function (e) {
      var el = e.target;
      if (!spell.off || !el || el.spellcheck !== true) return;
      if (el.getAttribute && el.getAttribute('spellcheck') === 'true') spell.changed.add(el);
      el.spellcheck = false;
    }, true);
    // <html> does not exist yet when the script runs at document creation.
    document.addEventListener('readystatechange', paintSpell);

    return {
      apply: function (r) {
        var host = hostOf();
        var wasDusk = cur.dusk;
        media.block = !!r.noautoplay;
        spell.off = !r.spellcheck;
        paintSpell();
        cur.dusk = (r.dusk || []).indexOf(host) !== -1;
        cur.hidden = (r.hidden && r.hidden[host]) || [];
        if (cur.dusk && !wasDusk) { darkAlready = false; if (document.readyState !== 'loading') darkAlready = pageIsDark(); }
        if (cur.dusk) watch();
        paintDusk();
        paintHidden();
      },
    };
  }
})
