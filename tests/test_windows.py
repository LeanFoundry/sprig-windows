"""Windows in the real app: moving tabs between windows, new and closed windows, restore.

    python tests/test_windows.py

A tab moved to another window keeps its page (no reload). A tab pulled out of the strip's row
and let go is reported to the app; let go over another window's strip it joins that window,
anywhere else it gets a window of its own, opened where it was dropped. Every window comes back
after a restart.

The drag runs on the strip through DevTools input events: the test checks that the tab shows it
is out of the row, then brings it back, since the strip's message channel cannot be intercepted.
The drop point is passed to the `tab.drop` verb, the step the strip's drop message triggers with
the mouse position, so the test needs no real mouse and works on a locked screen.
"""
import sys
import os

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, check, settle

WORLD = "smoke-windows"
EDGE = 4  # CSS px of resize band around an unmaximized window (app.rs EDGE)


def html(title):
    return ("text/html", f"<!doctype html><title>{title}</title><p>{title}</p>")


def windows(s):
    return s.call("windows")


def tab_ids(w):
    return [t["id"] for t in w["tabs"]]


def wait_windows(s, n):
    return s.wait_for(lambda: (lambda ws: ws if len(ws) == n else None)(windows(s)), timeout=15)


def mark_page(s, tab):
    """Leaves a mark in the page of `tab`, which a reload would wipe."""
    s.call("tab.activate", id=tab)
    s.wait_for(lambda: s.call("eval", js="document.readyState") == "complete")
    s.call("eval", js="window.__mark = 42; 0")


def marked(s):
    return s.call("eval", js="window.__mark || 0") == 42


def tab_box(s, tab):
    """The tab's box in the current window's strip, CSS px: left, top, width, height."""
    return s.call("eval", target="chrome", js=f"(()=>{{const r=document.querySelector('.tab[data-id=\"{tab}\"]').getBoundingClientRect();return [r.left,r.top,r.width,r.height]}})()")


def screen_point(s, w, css):
    """Screen point (physical px) of strip point `css` in window `w` (the current window)."""
    scale = s.call("state")["window"]["scale"]
    return int(w["rect"][0] + (EDGE + css[0]) * scale), int(w["rect"][1] + (EDGE + css[1]) * scale)


def strip_drag(s, tab, dx, dy):
    """Drags `tab` by (dx, dy) CSS px on the strip, notes whether it shows as out of the row
    there, then brings it back to where it started and lets go (no drop, no move). The tab is
    held near its left edge: the favicon, or on the active tab the site button, since pressing
    the address text edits it instead."""
    x, y, w, h = tab_box(s, tab)
    x0, y0 = x + 14, y + h / 2
    mouse = lambda kind, px, py, buttons: s.call("cdp", target="chrome", method="Input.dispatchMouseEvent",
                                                 params={"type": kind, "x": px, "y": py, "button": "left", "buttons": buttons, "clickCount": 1})
    mouse("mousePressed", x0, y0, 1)
    for i in range(1, 11):
        mouse("mouseMoved", x0 + dx * i / 10, y0 + dy * i / 10, 1)
    out = s.call("eval", target="chrome", js=f"document.querySelector('.tab[data-id=\"{tab}\"]').classList.contains('detaching')")
    mouse("mouseMoved", x0, y0, 1)
    back = s.call("eval", target="chrome", js=f"document.querySelector('.tab[data-id=\"{tab}\"]').classList.contains('detaching')")
    mouse("mouseReleased", x0, y0, 0)
    settle(0.3)
    return out, back


def main():
    routes = {f"/{n}": html(n) for n in ("a", "b", "c")}
    with PageServer(routes) as srv:
        with Sprig(WORLD) as s:
            s.call("resize", width=1100, height=700)
            ids = [s.call("tab.new", url=srv.url(f"/{n}")) for n in ("a", "b", "c")]
            settle(1.5)
            ws = windows(s)
            first = ws[0]["id"]
            check(len(ws) == 1 and all(i in tab_ids(ws[0]) for i in ids), "one window holds the three tabs")

            # Bench detach: the page moves without a reload.
            mark_page(s, ids[1])
            s.call("tab.detach", id=ids[1])
            ws = wait_windows(s, 2)
            check(ws[0]["current"] and tab_ids(ws[0]) == [ids[1]] and ws[0]["active"] == ids[1], "the detached tab is alone in a new, current window")
            check(ids[1] not in tab_ids(ws[1]), "the old window no longer lists it")
            check(marked(s), "its page moved with it, not reloaded")
            second = ws[0]["id"]

            # Bench attach: back into the first window; the emptied window closes.
            s.call("tab.attach", id=ids[1], window=first)
            ws = wait_windows(s, 1)
            check(ws[0]["id"] == first and ids[1] in tab_ids(ws[0]) and ws[0]["active"] == ids[1], "attached back, active, and the empty window closed")
            check(marked(s), "still the same page after the round trip")

            # The strip: a drag along the row reorders, a drag out of the row reports a drop.
            s.call("window.focus", id=first)
            settle(0.5)
            check(strip_drag(s, ids[2], -30, 0) == (False, False), "a drag along the row keeps the tab in it")
            check(strip_drag(s, ids[2], 20, 160) == (True, False), "pulled down out of the row the tab shows it is leaving; back in the row it stays")
            check(strip_drag(s, ids[2], 0, -60)[0], "so does a tab pulled up out of the row")
            check(len(windows(s)) == 1, "a tab brought back into its row stays in its window")

            # Dropped on the page, on no window's strip: a new window there. Not below the window: a new
            # window that does not fit above the taskbar there ends up higher than the drop point.
            w = windows(s)[0]
            drop = (w["rect"][0] + 300, w["rect"][1] + 250)
            s.call("tab.drop", id=ids[2], x=drop[0], y=drop[1])
            ws = wait_windows(s, 2)
            new = next(x for x in ws if x["id"] != first)
            check(tab_ids(new) == [ids[2]], "a tab dropped off the strip opens in a new window")
            check(abs(new["rect"][0] - drop[0]) < 300 and abs(new["rect"][1] - drop[1]) < 120,
                  f"the new window opens where the tab was dropped (window {new['rect'][:2]}, drop {list(drop)})")

            # Dropped on the first window's strip, between its first two tabs: it joins there.
            s.call("window.focus", id=first)
            settle(0.5)
            old = windows(s)[0]
            box = tab_box(s, tab_ids(old)[1])
            at = screen_point(s, old, (box[0] + 4, box[1] + box[3] / 2))
            ghost = "(()=>{const t=[...document.querySelectorAll('#tabs .tab')];const g=document.querySelector('#tabs .tab.ghost');return g?[t.indexOf(g),g.textContent]:null})()"

            # While the tab is dragged over the first window's strip, that strip shows it where it would land.
            s.call("tab.drag", id=ids[2], x=at[0], y=at[1])
            s.call("window.focus", id=first)
            settle(0.3)
            g = s.call("eval", target="chrome", js=ghost)
            check(g is not None and g[0] == 1 and "c" in g[1], f"the target strip shows the dragged tab, faded, between its first two tabs ({g})")
            s.call("tab.drag", id=ids[2], x=drop[0], y=drop[1])
            settle(0.2)
            check(s.call("eval", target="chrome", js=ghost) is None, "off the strip again, the landing place goes away")
            s.call("tab.drag", id=ids[2], x=at[0], y=at[1])
            settle(0.2)
            check(s.call("eval", target="chrome", js=ghost) is not None, "back over the strip, it shows again")
            s.call("tab.drag", id=ids[2])
            settle(0.2)
            check(s.call("eval", target="chrome", js=ghost) is None, "a drag that ends without a drop leaves no landing place")

            s.call("window.focus", id=new["id"])
            settle(0.3)
            s.call("tab.drag", id=ids[2], x=at[0], y=at[1])
            s.call("tab.drop", id=ids[2], x=at[0], y=at[1])
            ws = wait_windows(s, 1)
            check(ws[0]["id"] == first and ids[2] in tab_ids(ws[0]), "a tab dropped on another window's strip moves there and its window closes")
            ws = s.wait_for(lambda: (lambda w: w if tab_ids(w[0]).index(ids[2]) == 1 else None)(windows(s)), timeout=5)
            check(True, f"it lands between the tabs it was dropped between ({tab_ids(ws[0])})")
            settle(0.3)
            check(s.call("eval", target="chrome", js=ghost) is None, "the landing place gives way to the tab itself")

            # Ctrl+N and closing a window.
            s.call("cmd", id="new-window")
            ws = wait_windows(s, 2)
            check(ws[0]["current"] and len(ws[0]["tabs"]) == 1, "New window opens a window with one new tab")
            s.call("window.close", id=ws[0]["id"])
            wait_windows(s, 1)
            check(True, "closing a window keeps the app running")

            # Two windows across a restart.
            s.call("tab.detach", id=ids[0])
            wait_windows(s, 2)
            settle(4)  # the session is saved every 3 s
        with Sprig(WORLD, wipe=False) as s:
            ws = wait_windows(s, 2)
            urls = [[t["url"] for t in w["tabs"]] for w in ws]
            check(sorted(len(x) for x in urls) == [1, 3], f"both windows come back with their tabs ({urls})")
            check(any(x == [srv.url("/a")] for x in urls), "the detached tab is alone in its restored window")
    print("test_windows: all checks passed")


if __name__ == "__main__":
    main()
