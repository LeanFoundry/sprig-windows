"""Reader view in the real app: extraction, theme, toggling, and the places it must stay off.

    python tests/test_reader.py [screenshot-dir]

Pages come from a small local http.server. Screenshots (light and dark) go to the folder given,
or to %TEMP%\\sprig-reader.
"""
import json
import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, Png, WORLD, check, luma, open_page, page, png_bytes, settle

PARAGRAPHS = [
    "The harbour town woke slowly that morning, fog lifting off the water in thin sheets while the first ferry, loaded with crates of oranges and two bicycles, pulled away from the stone quay.",
    "Marta had kept the lighthouse ledger for thirty years, and in that time she had learned that weather rarely arrives alone: a falling glass, a restless gull, a smell of iron on the wind, and then the storm itself.",
    "By noon the shutters along the promenade were closed, the cafe owners had carried their chairs indoors, and the only sound was the low, patient groan of the breakwater taking the first heavy swells.",
]

ARTICLE = f"""<!doctype html><html lang="en"><head><meta charset="utf-8">
<title>The Lighthouse Ledger | Harbour Times</title>
<meta name="author" content="Ines Okafor">
<meta property="article:published_time" content="2026-03-14T09:30:00Z">
<meta property="og:site_name" content="Harbour Times">
<style>body{{font-family:sans-serif;margin:0;background:#fff}} .cookie{{position:fixed;bottom:0;left:0;right:0;background:#222;color:#fff;padding:12px}}</style></head>
<body>
<nav class="topnav"><a href="/">Home</a> <a href="/world">World</a> <a href="/sport">Sport</a> <a href="/weather">Weather</a></nav>
<div class="layout">
  <main>
    <article class="post-content">
      <h1>The Lighthouse Ledger</h1>
      <p class="byline">By Ines Okafor</p>
      <p>{PARAGRAPHS[0]}</p>
      <img src="/hero.png" alt="Fog over the harbour" width="400" height="200">
      <p>{PARAGRAPHS[1]} <a href="/archive/ledger">Read the archive</a>.</p>
      <h2>Before the storm</h2>
      <p>{PARAGRAPHS[2]}</p>
      <blockquote>The sea keeps better records than we do.</blockquote>
    </article>
    <section class="comments"><h3>Comments</h3><p>First! Great post, thanks for sharing, I will be sharing this with everyone I know, really.</p></section>
  </main>
  <aside class="sidebar"><h3>Related stories</h3><ul><li><a href="/a">Ten ferries you must ride</a></li><li><a href="/b">Orange prices fall</a></li></ul></aside>
</div>
<div class="cookie">We use cookies. Accept all cookies to continue browsing.</div>
<footer>Copyright Harbour Times. Subscribe to our newsletter.</footer>
</body></html>"""

THIN = "<!doctype html><title>App</title><body><div id=app><button>Open</button><p>Hi</p></div></body>"

OVERLAY = "document.getElementById('sprig-reader')"
SHADOW = OVERLAY + ".shadowRoot"
MENU_READER = "document.querySelector('.menu .mi[data-action=reader]')"


def has_overlay(s):
    return page(s, "!!" + OVERLAY) is True


def main():
    out_dir = sys.argv[1] if len(sys.argv) > 1 else os.path.join(tempfile.gettempdir(), "sprig-reader")
    os.makedirs(out_dir, exist_ok=True)
    routes = {"/article": ("text/html; charset=utf-8", ARTICLE), "/thin": ("text/html", THIN), "/hero.png": ("image/png", png_bytes(400, 200, (70, 120, 160)))}
    with PageServer(routes) as srv, Sprig(WORLD) as s:
        s.call("internal", message={"cmd": "set", "key": "theme", "value": "light"})
        open_page(s, srv.url("/article"))
        check(page(s, "document.querySelector('h1').textContent") == "The Lighthouse Ledger", "article page loaded")
        check(not has_overlay(s), "no reader overlay before the command")

        # Open from the real menu in the chrome strip.
        s.call("eval", target="chrome", js="document.getElementById('menu-btn').click()")
        s.wait_for(lambda: s.call("eval", target="chrome", js="!!" + MENU_READER))
        check(s.call("eval", target="chrome", js="!" + MENU_READER + ".disabled") is True, "menu entry 'Reader view' is enabled on a web page")
        s.call("eval", target="chrome", js=MENU_READER + ".click()")
        s.wait_for(lambda: has_overlay(s), timeout=10)
        check(True, "Reader view opens from the menu")
        settle(0.6)

        text = page(s, SHADOW + ".querySelector('article').innerText")
        check(page(s, SHADOW + ".querySelector('h1').textContent") == "The Lighthouse Ledger", "title is the article headline, not the site suffix")
        meta = page(s, SHADOW + ".querySelector('.meta').textContent")
        check("Ines Okafor" in meta, f"byline shown ({meta!r})")
        check("2026" in meta, f"publication date shown ({meta!r})")
        for p in PARAGRAPHS:
            check(p[:60] in text, "paragraph kept: " + p[:30] + "...")
        check("Before the storm" in text, "sub-heading kept")
        check("The sea keeps better records" in text, "quote kept")
        for junk in ("Related stories", "Ten ferries", "We use cookies", "Subscribe to our newsletter", "First! Great post", "World"):
            check(junk not in text, f"left out: {junk}")
        check(page(s, "document.querySelector('h1').textContent") == "The Lighthouse Ledger", "the page underneath is untouched")
        check(text.count("The Lighthouse Ledger") == 1, "headline appears once (as the title), not repeated in the body")
        check("By Ines Okafor" not in text, "byline line is not repeated in the body")
        imgs = json.loads(page(s, "JSON.stringify([..." + SHADOW + ".querySelectorAll('img')].map(i=>[i.src,i.alt]))"))
        check(len(imgs) == 1 and imgs[0][0].endswith("/hero.png") and imgs[0][1] == "Fog over the harbour", f"article image kept with its alt text ({imgs})")
        link = page(s, "[..." + SHADOW + ".querySelectorAll('a')].map(a=>a.href).join()")
        check(link.endswith("/archive/ledger"), f"in-article link kept ({link})")
        check(page(s, "getComputedStyle(document.documentElement).overflow") == "hidden", "page scroll is locked while reading")

        light = os.path.join(out_dir, "reader-light.png")
        s.call("shot", path=light)
        png = Png(light)
        x, y = png.width // 8, png.height // 2
        check(luma(png.at(x, y)) > 0.9, f"light theme paints a light background at ({x},{y}): {png.at(x, y)}")
        print("screenshot:", light)

        # Second press closes it; the dark theme setting gives the dark reader.
        s.call("cmd", id="reader")
        s.wait_for(lambda: not has_overlay(s))
        check(page(s, "getComputedStyle(document.documentElement).overflow") != "hidden", "second press closes the reader and restores scrolling")
        check(page(s, "getComputedStyle(document.querySelector('.topnav')).display") != "none", "the original page is back")
        s.call("internal", message={"cmd": "set", "key": "theme", "value": "dark"})
        settle()
        s.call("cmd", id="reader")
        s.wait_for(lambda: has_overlay(s))
        check(page(s, SHADOW + ".querySelector('.reader').dataset.theme") == "dark", "dark theme setting gives the dark reader")
        settle(0.6)
        dark = os.path.join(out_dir, "reader-dark.png")
        s.call("shot", path=dark)
        png = Png(dark)
        px = png.at(png.width // 8, png.height // 2)
        check(luma(px) < 0.15, f"dark theme paints a dark background: {px}")
        print("screenshot:", dark)

        # Esc closes it, sent as a real key event.
        for kind in ("keyDown", "keyUp"):
            s.call("cdp", method="Input.dispatchKeyEvent", params={"type": kind, "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27})
        s.wait_for(lambda: not has_overlay(s))
        check(True, "Esc closes the reader")

        # A page with almost no text is not an article.
        open_page(s, srv.url("/thin"))
        s.call("cmd", id="reader")
        settle(0.5)
        check(not has_overlay(s), "a page with no article text is left alone")

        # Internal pages never get it, from the command or the menu.
        tab = s.call("tab.new", url="sprig://settings#keyboard")
        s.call("tab.activate", id=tab)
        s.wait_for(lambda: page(s, "document.readyState") == "complete")
        s.call("cmd", id="reader")
        s.call("ui", message={"cmd": "menu", "action": "reader"})
        settle(0.5)
        check(not has_overlay(s), "no reader on sprig:// pages")
        s.call("eval", target="chrome", js="document.getElementById('menu-btn').click()")
        s.wait_for(lambda: s.call("eval", target="chrome", js="!!" + MENU_READER))
        check(s.call("eval", target="chrome", js=MENU_READER + ".disabled") is True, "menu entry is disabled on sprig:// pages")
        s.call("ui", message={"cmd": "overlay", "open": False})

        # The shortcut is listed in Settings > Keyboard.
        rows_js = "[...document.querySelectorAll('.row')].map(r=>r.innerText.replace(/\\s+/g,' ')).filter(t=>/Reader view/.test(t))"
        rows = s.wait_for(lambda: page(s, rows_js), timeout=10)
        check("Ctrl" in rows[0] and "Shift" in rows[0] and "R" in rows[0], f"Settings > Keyboard lists Reader view with Ctrl+Shift+R ({rows})")
    print("test_reader: all checks passed")


if __name__ == "__main__":
    main()
