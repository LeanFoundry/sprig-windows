"""The bookmark star and Ctrl+D in the real app.

    python tests/test_bookmark_star.py

The star in the address field shows whether the page is bookmarked; clicking it, or Ctrl+D,
bookmarks the page or removes its bookmark. The change goes to the browser's own bookmark store
(the one Bookmark Sidebar uses), so it survives a restart.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, check, open_page, settle

WORLD = "smoke-star"
STAR = "(()=>{const s=document.getElementById('star');return s.hidden?null:s.classList.contains('on')})()"


def star(s):
    return s.call("eval", target="chrome", js=STAR)


def stored(s, url):
    """Whether the browser's Bookmarks file of the default space lists `url`."""
    base = os.path.join(os.environ["LOCALAPPDATA"], f"Sprig ({s.world})", "profiles", "Default", "spaces")
    for space in os.listdir(base) if os.path.isdir(base) else []:
        path = os.path.join(base, space, "EBWebView", "Default", "Bookmarks")
        if os.path.exists(path):
            text = open(path, encoding="utf-8").read()
            return json.dumps(url)[1:-1] in text or url in text
    return False


def ctrl_d(s):
    # The command Ctrl+D is bound to. Sprig reads Ctrl/Alt/Shift from the physical keyboard
    # (GetAsyncKeyState in keys.rs), so a synthetic key event can never carry Ctrl; the chord to
    # command lookup is covered by the shortcut unit tests in commands.rs.
    s.call("cmd", id="bookmark")


def main():
    with PageServer({"/a": ("text/html", "<!doctype html><title>Page A</title><p>a"),
                     "/b": ("text/html", "<!doctype html><title>Other</title><p>b")}) as srv:
        url = srv.url("/a")
        with Sprig(WORLD) as s:
            s.call("nav", url="sprig://newtab")
            settle(0.5)
            check(star(s) is None, "no star on the new tab page")
            open_page(s, url)
            settle(0.5)
            check(star(s) is False, "a web page shows a hollow star")

            s.call("eval", target="chrome", js="document.getElementById('star').click(), 0")
            settle(0.3)
            check(star(s) is True, "clicking the star fills it at once")
            s.wait_for(lambda: stored(s, url) or None, timeout=20)
            check(True, "the page is in the browser's bookmark store")
            # An open tab hides its own bookmark row, so check from another page.
            s.call("nav", url=srv.url("/b"))
            s.wait_for(lambda: star(s) is False or None, timeout=10)
            items = s.call("suggest", q="Page A")
            check(any(i["kind"] == "bookmark" and i["url"] == url for i in items), f"the address field suggests it as a bookmark ({items})")
            open_page(s, url)
            s.wait_for(lambda: star(s) is True or None, timeout=10)

            ctrl_d(s)
            s.wait_for(lambda: star(s) is False or None, timeout=5)
            check(True, "Ctrl+D on a bookmarked page removes the bookmark")
            s.wait_for(lambda: (not stored(s, url)) or None, timeout=20)
            check(True, "and the store no longer lists it")

            ctrl_d(s)
            s.wait_for(lambda: star(s) is True or None, timeout=5)
            check(True, "Ctrl+D bookmarks it again")
            s.wait_for(lambda: stored(s, url) or None, timeout=20)

        with Sprig(WORLD, wipe=False) as s:
            open_page(s, url)
            s.wait_for(lambda: star(s) is True or None, timeout=10)
            check(True, "after a restart the star is still filled")
    print("test_bookmark_star: all checks passed")


if __name__ == "__main__":
    main()
