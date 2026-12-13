"""Dusk (dark pages per site) in the real app.

    python tests/test_dusk.py

Light pages on a switched-on host are darkened before first paint, images keep their colours,
already-dark pages and other hosts are left alone, and the choice survives a restart.
"""
import os
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, Png, WORLD, check, data_file, luma, open_page, page, png_bytes, settle

LIGHT = """<!doctype html><html><head><meta charset="utf-8"><title>Light</title>
<style>body{margin:0;background:#fff;color:#222;font:20px sans-serif} #box{height:200px;background:#f4f4f4} img{display:block}</style></head>
<body><h1>A light page</h1><div id="box">content</div><img id="pic" src="/red.png" width="200" height="120"></body></html>"""

DARK = """<!doctype html><html><head><meta charset="utf-8"><title>Dark</title>
<style>html,body{margin:0;background:#101318;color:#ddd;font:20px sans-serif;min-height:100vh}</style></head>
<body><h1>A dark page</h1><p>Already dark by itself.</p></body></html>"""

ROOT_FILTER = "getComputedStyle(document.documentElement).filter"
MENU_DUSK = "document.querySelector('.menu .mi[data-action=dark-page]')"


def filt(s):
    return page(s, ROOT_FILTER)


def darkened(s):
    return "invert" in filt(s)


def shot_pixel(s, path, fx, fy):
    s.call("shot", path=path)
    png = Png(path)
    return png.at(int(png.width * fx), int(png.height * fy))


def main():
    out = os.path.join(tempfile.gettempdir(), "sprig-dusk")
    os.makedirs(out, exist_ok=True)
    routes = {
        "/light": ("text/html; charset=utf-8", LIGHT),
        "/dark": ("text/html; charset=utf-8", DARK),
        "/red.png": ("image/png", png_bytes(200, 120, (200, 40, 40))),
    }
    with PageServer(routes) as srv:
        with Sprig(WORLD) as s:
            light_tab = open_page(s, srv.url("/light"))
            check(filt(s) == "none", "light page is untouched while dusk is off for the site")
            px = shot_pixel(s, os.path.join(out, "before.png"), 0.9, 0.5)
            check(luma(px) > 0.9, f"page paints light before ({px})")

            # Turn on from the menu.
            s.call("eval", target="chrome", js="document.getElementById('menu-btn').click()")
            s.wait_for(lambda: s.call("eval", target="chrome", js="!!" + MENU_DUSK))
            label = s.call("eval", target="chrome", js=MENU_DUSK + ".textContent")
            check(label == "Dark page on this site", f"menu offers to turn dusk on ({label!r})")
            s.call("eval", target="chrome", js=MENU_DUSK + ".click()")
            s.wait_for(lambda: darkened(s), timeout=10)
            check(True, "page is darkened live, without a reload")
            settle(0.5)
            px = shot_pixel(s, os.path.join(out, "after.png"), 0.9, 0.5)
            check(luma(px) < 0.2, f"darkened page paints dark ({px})")
            png = Png(os.path.join(out, "after.png"))
            check(page(s, "getComputedStyle(document.getElementById('pic')).filter").count("invert") == 1, "pictures are turned back")
            # Find the picture's centre in device pixels and compare with its real colour.
            r = page(s, "(()=>{const b=document.getElementById('pic').getBoundingClientRect();return [(b.left+b.width/2)*devicePixelRatio,(b.top+b.height/2)*devicePixelRatio]})()")
            pic = png.at(int(r[0]), int(r[1]))
            # Two stacked filters are not an exact inverse (each clamps), so the colour is close, not identical.
            check(pic[0] > 140 and pic[1] < 90 and pic[2] < 90 and all(abs(a - b) <= 40 for a, b in zip(pic, (200, 40, 40))), f"picture keeps its own colours, still clearly red ({pic})")
            check(data_file(s, "dusk.json") == {"sites": ["127.0.0.1"]}, f"dusk.json keyed by host ({data_file(s, 'dusk.json')})")

            s.call("eval", target="chrome", js="document.getElementById('menu-btn').click()")
            s.wait_for(lambda: s.call("eval", target="chrome", js="!!" + MENU_DUSK))
            label = s.call("eval", target="chrome", js=MENU_DUSK + ".textContent")
            check(label == "Turn off dark page", f"menu offers to turn it off ({label!r})")
            s.call("ui", message={"cmd": "overlay", "open": False})

            # Document-created: reload and fresh tabs are dark at once.
            s.call("cmd", id="reload")
            settle(0.5)
            s.wait_for(lambda: page(s, "document.readyState") == "complete")
            check(darkened(s), "still dark after a reload")
            for i in range(3):
                open_page(s, srv.url("/light") + f"?n={i}")
                check(darkened(s), f"a new tab on the site is dark from its first document ({i + 1}/3)")

            # An already-dark page is left alone, as are other hosts.
            open_page(s, srv.url("/dark"))
            settle(0.4)
            check(filt(s) == "none", "an already-dark page on the same host is left alone")
            px = shot_pixel(s, os.path.join(out, "dark-page.png"), 0.9, 0.5)
            check(luma(px) < 0.15, f"already-dark page still paints dark, not inverted ({px})")
            open_page(s, srv.url("/light", host="localhost"))
            check(filt(s) == "none", "another host is untouched")

            # The command turns it off again, live, on the open tab.
            open_page(s, srv.url("/light") + "?c=1")
            check(darkened(s), "back on the site: dark")
            s.call("cmd", id="dark-page")
            s.wait_for(lambda: not darkened(s), timeout=10)
            check(data_file(s, "dusk.json") == {"sites": []}, "command toggled it off and saved")
            s.call("cmd", id="dark-page")
            s.wait_for(lambda: darkened(s), timeout=10)
            check(True, "command toggles it back on")

            # Settings > Privacy lists the site with a button that turns it off.
            settings = s.call("tab.new", url="sprig://settings#privacy")
            s.call("tab.activate", id=settings)
            btn = "document.querySelector('button[data-dusk=off]')"
            s.wait_for(lambda: page(s, "!!" + btn), timeout=10)
            check(page(s, btn + ".dataset.host") == "127.0.0.1", "Settings > Privacy lists 127.0.0.1 under dark pages")
            page(s, btn + ".click()")
            s.wait_for(lambda: data_file(s, "dusk.json") == {"sites": []}, timeout=10)
            check(True, "Turn off in Settings removes the site")
            s.call("tab.activate", id=light_tab)
            s.wait_for(lambda: not darkened(s), timeout=10)
            check(True, "the open tab on that site went light again")
            s.call("cmd", id="dark-page")
            s.wait_for(lambda: data_file(s, "dusk.json") == {"sites": ["127.0.0.1"]}, timeout=10)

        # Restart with the same data folder: the site is still dark.
        with Sprig(WORLD, wipe=False) as s:
            open_page(s, srv.url("/light") + "?restart=1")
            check(darkened(s), "after a restart the site is still dark from the first document")
            open_page(s, srv.url("/light", host="localhost"))
            check(filt(s) == "none", "other hosts still untouched after the restart")
    print("test_dusk: all checks passed")


if __name__ == "__main__":
    main()
