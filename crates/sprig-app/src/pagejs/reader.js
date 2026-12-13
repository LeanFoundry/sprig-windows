/* Reader view. Called as (function (opts) {...})(opts) with opts = { dark: bool }.
   Pulls the article out of the page, then shows it in a full-window overlay with its own styles.
   A second call closes the overlay. Returns 'opened', 'closed', 'unreadable' or 'unavailable'. */
(function (opts) {
  'use strict';
  var KEY = Symbol.for('sprig.reader');
  if (window[KEY]) { window[KEY].close(); return 'closed'; }
  if (!/^(https?|file):$/.test(location.protocol) || location.hostname === 'sprig.localhost') return 'unavailable';
  if (!document.body) return 'unavailable';

  var UNLIKELY = /-ad-|ad-break|(^|[\s_-])ads?([\s_-]|$)|advert|banner|breadcrumb|combx|comment|community|consent|cookie|disqus|extra|footer|gdpr|header-|legend|masthead|menu|modal|newsletter|pager|pagination|popup|promo|recommend|related|remark|replies|rss|shoutbox|sidebar|skyscraper|social|sponsor|subscribe|supplemental|toolbar|widget|share/i;
  var OKMAYBE = /and|article|body|column|content|main|shadow|story|post/i;
  var POSITIVE = /article|body|content|entry|hentry|h-entry|main|page|post|text|blog|story/i;
  var NEGATIVE = /hidden|banner|combx|comment|contact|footer|gdpr|masthead|media|meta|outbrain|promo|related|scroll|share|shoutbox|sidebar|skyscraper|sponsor|shopping|tags|widget/i;
  var SKIP = { SCRIPT: 1, STYLE: 1, NOSCRIPT: 1, TEMPLATE: 1, NAV: 1, ASIDE: 1, FOOTER: 1, FORM: 1, IFRAME: 1, OBJECT: 1, EMBED: 1,
    BUTTON: 1, INPUT: 1, SELECT: 1, TEXTAREA: 1, SVG: 1, CANVAS: 1, AUDIO: 1, VIDEO: 1, DIALOG: 1, LINK: 1, META: 1, MENU: 1 };
  var KEEP = { P: 1, H1: 1, H2: 1, H3: 1, H4: 1, H5: 1, H6: 1, UL: 1, OL: 1, LI: 1, BLOCKQUOTE: 1, PRE: 1, CODE: 1, EM: 1, I: 1, STRONG: 1,
    B: 1, A: 1, BR: 1, HR: 1, FIGURE: 1, FIGCAPTION: 1, IMG: 1, TABLE: 1, THEAD: 1, TBODY: 1, TFOOT: 1, TR: 1, TD: 1, TH: 1,
    CAPTION: 1, SUB: 1, SUP: 1, MARK: 1, DL: 1, DT: 1, DD: 1, CITE: 1, Q: 1, S: 1, DEL: 1, INS: 1, ABBR: 1, SMALL: 1, KBD: 1,
    SAMP: 1, VAR: 1, U: 1 };
  var INLINE = { A: 1, EM: 1, I: 1, STRONG: 1, B: 1, CODE: 1, BR: 1, SUB: 1, SUP: 1, MARK: 1, CITE: 1, Q: 1, S: 1, DEL: 1, INS: 1,
    ABBR: 1, SMALL: 1, KBD: 1, SAMP: 1, VAR: 1, U: 1 };
  var FLATTEN = { DIV: 1, SECTION: 1, ARTICLE: 1, MAIN: 1, HEADER: 1, SPAN: 1, CENTER: 1, FONT: 1, PICTURE: 1, LABEL: 1, TIME: 1, SUMMARY: 1, DETAILS: 1, HGROUP: 1, FIELDSET: 1, BODY: 1 };

  function words(s) { return (s || '').replace(/\s+/g, ' ').trim(); }
  function textOf(el) { return words(el.textContent); }
  function tagOf(el) { return el.tagName.toUpperCase(); }

  function visible(el) {
    if (el.hidden || el.getAttribute('aria-hidden') === 'true') return false;
    var cs = getComputedStyle(el);
    return cs.display !== 'none' && cs.visibility !== 'hidden';
  }

  var junkCache = new WeakMap();
  function junk(el) {
    if (!el || el === document.body || el === document.documentElement) return false;
    if (junkCache.has(el)) return junkCache.get(el);
    var bad = false;
    var t = tagOf(el);
    var role = (el.getAttribute('role') || '').toLowerCase();
    var sig = (typeof el.className === 'string' ? el.className : '') + ' ' + el.id;
    if (SKIP[t]) bad = true;
    else if (/^(navigation|complementary|banner|contentinfo|dialog|alertdialog|search|menu|menubar)$/.test(role)) bad = true;
    else if (el.getAttribute('aria-modal') === 'true') bad = true;
    else if (UNLIKELY.test(sig) && !OKMAYBE.test(sig)) bad = true;
    else if (!visible(el)) bad = true;
    if (!bad) bad = junk(el.parentElement);
    junkCache.set(el, bad);
    return bad;
  }

  function linkDensity(el) {
    var total = textOf(el).length;
    if (!total) return 0;
    var links = 0;
    var as = el.getElementsByTagName('a');
    for (var i = 0; i < as.length; i++) {
      var href = as[i].getAttribute('href') || '';
      var k = textOf(as[i]).length;
      links += href.charAt(0) === '#' ? k * 0.3 : k;
    }
    return links / total;
  }

  function classWeight(el) {
    var w = 0;
    var cls = typeof el.className === 'string' ? el.className : '';
    if (cls) { if (NEGATIVE.test(cls)) w -= 25; if (POSITIVE.test(cls)) w += 25; }
    if (el.id) { if (NEGATIVE.test(el.id)) w -= 25; if (POSITIVE.test(el.id)) w += 25; }
    return w;
  }

  function baseScore(el) {
    var t = tagOf(el);
    var s = classWeight(el);
    if (t === 'DIV' || t === 'ARTICLE' || t === 'SECTION' || t === 'MAIN') s += (t === 'ARTICLE' ? 10 : 5);
    else if (t === 'PRE' || t === 'TD' || t === 'BLOCKQUOTE') s += 3;
    else if (/^(ADDRESS|OL|UL|DL|DD|DT|LI|FORM)$/.test(t)) s -= 3;
    else if (/^(H[1-6]|TH)$/.test(t)) s -= 5;
    return s;
  }

  function findTop() {
    var scores = new Map();
    function bump(el, v) {
      if (!el || el === document.documentElement) return;
      if (!scores.has(el)) scores.set(el, baseScore(el));
      scores.set(el, scores.get(el) + v);
    }
    var ps = document.body.querySelectorAll('p, pre, td, blockquote');
    for (var i = 0; i < ps.length; i++) {
      var p = ps[i];
      if (junk(p)) continue;
      var text = textOf(p);
      if (text.length < 25) continue;
      var s = 1 + (text.match(/[,\u3001\uff0c]/g) || []).length + Math.min(Math.floor(text.length / 100), 3);
      bump(p.parentElement, s);
      if (p.parentElement) bump(p.parentElement.parentElement, s / 2);
    }
    var top = null, best = 0;
    scores.forEach(function (v, el) {
      var adj = v * (1 - linkDensity(el));
      scores.set(el, adj);
      if (adj > best && el !== document.body) { best = adj; top = el; }
    });
    if (!top) {
      top = document.querySelector('article, main, [role=main]') || document.body;
    } else {
      var art = top.closest('article');
      if (art && art !== top && textOf(art).length < textOf(top).length * 1.8) top = art;
    }
    return { top: top, scores: scores, best: best };
  }

  function absolute(url) {
    try { return new URL(url, document.baseURI).href; } catch (e) { return ''; }
  }

  function cleanTitle() {
    var og = document.querySelector('meta[property="og:title"], meta[name="twitter:title"]');
    var doc = words(document.title);
    var h1s = Array.prototype.filter.call(document.querySelectorAll('h1'), function (h) { return !junk(h) && textOf(h).length > 3; });
    var h1 = h1s.length ? textOf(h1s[0]) : '';
    if (h1 && (!doc || doc.indexOf(h1) !== -1 || h1s.length === 1)) return h1;
    if (og && words(og.content)) return words(og.content);
    var parts = doc.split(/\s[|\u2013\u2014\-:\u00b7]\s/);
    if (parts.length > 1) parts.sort(function (a, b) { return b.length - a.length; });
    return parts[0] || h1 || location.hostname;
  }

  function metaContent(sel) {
    var m = document.querySelector(sel);
    return m ? words(m.content || m.getAttribute('content')) : '';
  }

  function findByline(top) {
    var m = metaContent('meta[name="author"], meta[property="article:author"], meta[name="byline"]');
    if (m && !/^https?:/.test(m)) return m;
    var el = (top.querySelector('[rel="author"], [itemprop="author"], .byline, .author, [class*="byline"], [class*="author"]') ||
      document.querySelector('[rel="author"], [itemprop="author"], .byline, .author, [class*="byline"]'));
    if (el && (!junk(el) || el.closest('header, article'))) {
      var t = textOf(el);
      if (t.length > 0 && t.length < 100) return t.replace(/^by\s+/i, '');
    }
    return '';
  }

  function findDate(top) {
    var raw = metaContent('meta[property="article:published_time"], meta[name="date"], meta[itemprop="datePublished"]');
    if (!raw) {
      var t = top.querySelector('time[datetime]') || document.querySelector('time[datetime]');
      if (t) raw = t.getAttribute('datetime');
    }
    var d = raw ? new Date(raw) : null;
    if (d && !isNaN(d)) return d.toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' });
    return '';
  }

  function lazySrc(img) {
    var src = img.currentSrc || img.getAttribute('src') || '';
    if (!src || /^data:image\/(gif|png);base64,.{0,200}$/.test(src)) {
      src = img.getAttribute('data-src') || img.getAttribute('data-lazy-src') || img.getAttribute('data-original') || src;
    }
    return src;
  }

  function goodImage(img) {
    var sig = (img.className || '') + ' ' + (img.id || '') + ' ' + (img.getAttribute('src') || '');
    if (/pixel|tracking|spacer|sprite|avatar|emoji|badge|logo|icon/i.test(sig)) return false;
    var w = img.naturalWidth || parseInt(img.getAttribute('width') || '0', 10);
    var h = img.naturalHeight || parseInt(img.getAttribute('height') || '0', 10);
    if ((w && w < 60) || (h && h < 40)) return false;
    return true;
  }

  function makeLink(a) {
    var href = a.getAttribute('href') || '';
    if (!href || href.charAt(0) === '#' || /^javascript:/i.test(href)) return null;
    var abs = absolute(href);
    if (!/^(https?|mailto):/i.test(abs)) return null;
    var el = document.createElement('a');
    el.href = abs;
    el.rel = 'noopener noreferrer';
    return el;
  }

  function build(node, out) {
    for (var c = node.firstChild; c; c = c.nextSibling) {
      if (c.nodeType === 3) { out.appendChild(document.createTextNode(c.nodeValue)); continue; }
      if (c.nodeType !== 1) continue;
      var t = tagOf(c);
      if (SKIP[t] || junk(c)) continue;
      if (t === 'IMG') {
        var src = absolute(lazySrc(c));
        if (!/^(https?:|data:image\/(png|jpe?g|gif|webp|avif))/i.test(src) || !goodImage(c)) continue;
        var img = document.createElement('img');
        img.src = src;
        img.alt = c.getAttribute('alt') || '';
        img.loading = 'lazy';
        out.appendChild(img);
        continue;
      }
      if (FLATTEN[t]) {
        var txt = textOf(c);
        if (c.getElementsByTagName('a').length && linkDensity(c) > 0.5 && txt.length < 300) continue;
        build(c, out);
        continue;
      }
      if (!KEEP[t]) { build(c, out); continue; }
      if (t === 'A') {
        var link = makeLink(c);
        if (!link) { build(c, out); continue; }
        build(c, link);
        if (words(link.textContent) || link.querySelector('img')) out.appendChild(link);
        continue;
      }
      if (/^(UL|OL|DL)$/.test(t) && linkDensity(c) > 0.6 && textOf(c).length < 600) continue;
      var tx = textOf(c);
      if (state.byline && tx.length < 120 && tx.replace(/^by\s+/i, '') === state.byline) continue;
      if (t === 'P' && tx.length < 40 && /^(share|tweet|advertisement|sponsored|read more|related|sign up|subscribe)/i.test(tx)) continue;
      if (/^H[1-6]$/.test(t) && (t === 'H1' || tx === state.title)) {
        if (tx === state.title) continue;
        t = 'H2';
      }
      var el = document.createElement(t.toLowerCase());
      if (t === 'TD' || t === 'TH') {
        if (c.colSpan > 1) el.colSpan = c.colSpan;
        if (c.rowSpan > 1) el.rowSpan = c.rowSpan;
      }
      build(c, el);
      var empty = !words(el.textContent) && !el.querySelector('img');
      if (empty && t !== 'HR' && t !== 'BR') continue;
      out.appendChild(el);
    }
  }

  /* Loose inline runs at the top level become paragraphs. */
  function paragraphs(container) {
    var run = [];
    function flush(before) {
      var has = run.some(function (n) { return n.nodeType === 1 || words(n.nodeValue); });
      if (has) {
        var p = document.createElement('p');
        container.insertBefore(p, run[0]);
        run.forEach(function (n) { p.appendChild(n); });
        if (!words(p.textContent) && !p.querySelector('img')) p.remove();
      } else {
        run.forEach(function (n) { n.remove(); });
      }
      run = [];
    }
    Array.prototype.slice.call(container.childNodes).forEach(function (n) {
      var inline = n.nodeType === 3 || (n.nodeType === 1 && (INLINE[n.tagName.toUpperCase()] || n.tagName.toUpperCase() === 'IMG'));
      if (inline) run.push(n); else flush();
    });
    flush();
  }

  /* ---- extraction ---- */
  var state = { title: cleanTitle() };
  var found = findTop();
  var top = found.top;
  var box = document.createElement('div');
  var parent = top.parentElement;
  var threshold = Math.max(10, found.best * 0.2);
  state.byline = findByline(top);
  state.date = findDate(top);
  // The chosen element and its content-like siblings, in document order.
  var sources = [top];
  if (parent && top !== document.body) {
    sources = [];
    Array.prototype.forEach.call(parent.children, function (sib) {
      if (sib === top) { sources.push(sib); return; }
      if (junk(sib)) return;
      var sc = found.scores.get(sib) || 0;
      var t = tagOf(sib);
      if (sc >= threshold) sources.push(sib);
      else if (t === 'P') {
        var len = textOf(sib).length;
        if (len > 80 && linkDensity(sib) < 0.25) sources.push(sib);
      }
    });
  }
  sources.forEach(function (s) {
    if (tagOf(s) === 'P') { var p = document.createElement('p'); build(s, p); box.appendChild(p); }
    else build(s, box);
  });
  paragraphs(box);

  var textLength = words(box.textContent).length;
  if (textLength < 140) return 'unreadable';

  state.site = metaContent('meta[property="og:site_name"]') || location.hostname.replace(/^www\./, '');
  var wordCount = words(box.textContent).split(' ').length;
  state.minutes = Math.max(1, Math.round(wordCount / 230));

  /* ---- the overlay ---- */
  var CSS_TEXT =
    ':host{all:initial}' +
    '.reader{position:absolute;inset:0;overflow:auto;background:var(--bg);color:var(--fg);font:20px/1.7 Georgia,Cambria,"Times New Roman",serif;-webkit-font-smoothing:antialiased}' +
    '.reader[data-theme=light]{--bg:#faf8f3;--fg:#1f1f1f;--muted:#6b6b6b;--link:#1a5fb4;--rule:#dcd8cc;--bar:#f0ece2;--code:#efebe0}' +
    '.reader[data-theme=dark]{--bg:#17181a;--fg:#d9d9d9;--muted:#8f9296;--link:#8ab4f8;--rule:#34373b;--bar:#222427;--code:#222427}' +
    '.bar{position:sticky;top:0;z-index:1;display:flex;gap:6px;justify-content:flex-end;align-items:center;padding:8px 16px;background:var(--bar);border-bottom:1px solid var(--rule);font:13px "Segoe UI",system-ui,sans-serif}' +
    '.bar .label{margin-right:auto;color:var(--muted)}' +
    '.bar button{font:inherit;color:var(--fg);background:transparent;border:1px solid var(--rule);border-radius:6px;padding:4px 10px;cursor:pointer}' +
    '.bar button:hover{background:var(--rule)}' +
    'article{max-width:42rem;margin:0 auto;padding:48px 24px 120px}' +
    'h1{font-size:2.1em;line-height:1.2;margin:0 0 .4em;font-weight:700}' +
    '.meta{font:14px/1.5 "Segoe UI",system-ui,sans-serif;color:var(--muted);margin:0 0 2.2em;padding-bottom:1.2em;border-bottom:1px solid var(--rule)}' +
    'h2,h3,h4,h5,h6{line-height:1.3;margin:1.6em 0 .5em}h2{font-size:1.5em}h3{font-size:1.25em}h4,h5,h6{font-size:1.05em}' +
    'p,ul,ol,dl,table,pre,figure,blockquote{margin:0 0 1.1em}' +
    'a{color:var(--link)}' +
    'img{max-width:100%;height:auto;display:block;margin:1.4em auto;border-radius:4px}' +
    'figure{margin:1.4em 0}figcaption{font:14px/1.5 "Segoe UI",system-ui,sans-serif;color:var(--muted);text-align:center}' +
    'blockquote{border-left:3px solid var(--rule);padding-left:1em;color:var(--muted);font-style:italic}' +
    'pre{background:var(--code);padding:14px 16px;border-radius:6px;overflow:auto;font:14px/1.5 Consolas,"Courier New",monospace}' +
    'code,kbd,samp{font:.85em Consolas,"Courier New",monospace;background:var(--code);padding:1px 4px;border-radius:3px}pre code{background:none;padding:0}' +
    'table{border-collapse:collapse;display:block;overflow:auto}td,th{border:1px solid var(--rule);padding:6px 10px;font-size:.9em}' +
    'hr{border:0;border-top:1px solid var(--rule);margin:2em 0}';

  var host = document.createElement('div');
  host.id = 'sprig-reader';
  host.style.cssText = 'all:initial;position:fixed;left:0;top:0;right:0;bottom:0;z-index:2147483647;display:block';
  var root = host.attachShadow({ mode: 'open' });
  var sheet = new CSSStyleSheet();
  sheet.replaceSync(CSS_TEXT);
  root.adoptedStyleSheets = [sheet];

  var reader = document.createElement('div');
  reader.className = 'reader';
  reader.tabIndex = -1;
  reader.dataset.theme = opts && opts.dark ? 'dark' : 'light';

  var bar = document.createElement('div');
  bar.className = 'bar';
  var label = document.createElement('span');
  label.className = 'label';
  label.textContent = 'Reader view' + (state.site ? ' \u00b7 ' + state.site : '');
  function barButton(text, title, fn) {
    var b = document.createElement('button');
    b.textContent = text;
    b.title = title;
    b.addEventListener('click', fn);
    bar.appendChild(b);
    return b;
  }
  bar.appendChild(label);
  var size = 20;
  function setSize(n) { size = Math.max(14, Math.min(32, n)); reader.style.fontSize = size + 'px'; }
  barButton('A\u2212', 'Smaller text', function () { setSize(size - 2); });
  barButton('A+', 'Larger text', function () { setSize(size + 2); });
  barButton('Light / dark', 'Switch the reading theme', function () { reader.dataset.theme = reader.dataset.theme === 'dark' ? 'light' : 'dark'; });
  barButton('Close', 'Back to the page (Esc)', function () { api.close(); });

  var article = document.createElement('article');
  var h1 = document.createElement('h1');
  h1.textContent = state.title;
  var meta = document.createElement('div');
  meta.className = 'meta';
  meta.textContent = [state.byline, state.date, state.minutes + ' min read'].filter(Boolean).join(' \u00b7 ');
  article.append(h1, meta, box);
  reader.append(bar, article);
  root.appendChild(reader);

  var lock = new CSSStyleSheet();
  lock.replaceSync('html,body{overflow:hidden !important}');
  document.adoptedStyleSheets = Array.from(document.adoptedStyleSheets).concat([lock]);
  (document.documentElement).appendChild(host);

  function onKey(e) {
    if (e.key === 'Escape') { e.preventDefault(); e.stopImmediatePropagation(); api.close(); }
  }
  window.addEventListener('keydown', onKey, true);

  var api = {
    host: host,
    close: function () {
      window.removeEventListener('keydown', onKey, true);
      host.remove();
      document.adoptedStyleSheets = Array.from(document.adoptedStyleSheets).filter(function (s) { return s !== lock; });
      delete window[KEY];
    },
  };
  window[KEY] = api;
  reader.focus();
  return 'opened';
})
