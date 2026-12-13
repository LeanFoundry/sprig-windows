"""Curtain (hidden elements per site) in the real app.

    python tests/test_curtain.py

The picker from the menu hides the element you click, the choice is saved by host in hidden.json,
fresh documents on that host never show it, other hosts keep it, Esc cancels, and Settings > Privacy
removes it again.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, WORLD, check, data_file, open_page, page, settle

PAGE = """<!doctype html><html><head><meta charset="utf-8"><title>Banner</title>
<style>body{margin:0;font:20px sans-serif} #banner{height:120px;background:#fc3;padding:20px}</style></head>
<body><div id="banner">We use cookies</div><p id="text">The article.</p></body></html>"""

MENU_HIDE = "document.querySelector('.menu .mi[data-action=hide-element]')"
SHOWN = "getComputedStyle(document.getElementById('banner')).display !== 'none'"
PICKER = "!!document.getElementById('sprig-picker')"
# The picker listens on document in the capture phase, so synthetic events reach it like real ones.
PICK_BANNER = ("(()=>{const el=document.getElementById('banner');"
               "el.dispatchEvent(new MouseEvent('mousemove',{bubbles:true}));"
               "el.dispatchEvent(new MouseEvent('click',{bubbles:true}));return 0})()")
ESCAPE = "document.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true})),0"


def main():
    routes = {"/page": ("text/html; charset=utf-8", PAGE)}
    with PageServer(routes) as srv:
        with Sprig(WORLD) as s:
            tab = open_page(s, srv.url("/page"))
            check(page(s, SHOWN), "banner shows before anything is hidden")

            # Esc cancels the picker and hides nothing.
            s.call("cmd", id="hide-element")
            s.wait_for(lambda: page(s, PICKER), timeout=10)
            page(s, ESCAPE)
            s.wait_for(lambda: not page(s, PICKER), timeout=10)
            settle(0.3)
            check(page(s, SHOWN) and data_file(s, "hidden.json") in (None, {}), "Esc cancels the picker and hides nothing")

            # Start from the menu and click the banner.
            s.call("eval", target="chrome", js="document.getElementById('menu-btn').click()")
            s.wait_for(lambda: s.call("eval", target="chrome", js="!!" + MENU_HIDE))
            s.call("eval", target="chrome", js=MENU_HIDE + ".click()")
            s.wait_for(lambda: page(s, PICKER), timeout=10)
            page(s, PICK_BANNER)
            s.wait_for(lambda: not page(s, SHOWN), timeout=10)
            check(not page(s, PICKER), "picking the banner hides it live and closes the picker")
            saved = data_file(s, "hidden.json") or {}
            check(list(saved) == ["127.0.0.1"] and saved["127.0.0.1"][0]["selector"] == "#banner",
                  f"hidden.json keeps the selector by host ({saved})")
            check(page(s, "getComputedStyle(document.getElementById('text')).display") != "none", "the rest of the page stays")

            # New documents on the host never show it; other hosts keep it.
            open_page(s, srv.url("/page") + "?n=1")
            check(not page(s, SHOWN), "a new tab on the site never shows the banner")
            open_page(s, srv.url("/page", host="localhost"))
            check(page(s, SHOWN), "another host still shows the banner")

            # Settings > Privacy lists it and Remove brings it back on the open tab.
            settings = s.call("tab.new", url="sprig://settings#privacy")
            s.call("tab.activate", id=settings)
            btn = "document.querySelector('button[data-selector=\"#banner\"]')"
            s.wait_for(lambda: page(s, "!!" + btn), timeout=10)
            check(page(s, btn + ".dataset.host") == "127.0.0.1", "Settings > Privacy lists #banner under 127.0.0.1")
            page(s, btn + ".click()")
            s.wait_for(lambda: (data_file(s, "hidden.json") or {}) == {}, timeout=10)
            check(True, "Remove in Settings deletes it from hidden.json")
            s.call("tab.activate", id=tab)
            s.wait_for(lambda: page(s, SHOWN), timeout=10)
            check(True, "the open tab shows the banner again")

            # Hide it again for the restart check.
            s.call("cmd", id="hide-element")
            s.wait_for(lambda: page(s, PICKER), timeout=10)
            page(s, PICK_BANNER)
            s.wait_for(lambda: not page(s, SHOWN), timeout=10)

        with Sprig(WORLD, wipe=False) as s:
            open_page(s, srv.url("/page") + "?restart=1")
            check(not page(s, SHOWN), "after a restart the banner is hidden from the first document")
    print("test_curtain: all checks passed")


if __name__ == "__main__":
    main()
