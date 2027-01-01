"""Clicks on the tab strip against the real app (world smoke-tab-click). Standard library only.

    python tests/test_tab_click.py
"""
import ctypes
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig  # noqa: E402
from test_split import WM_LBUTTONDOWN, WM_LBUTTONUP, mouse  # noqa: E402

WORLD = "smoke-tab-click"
EDITING = "document.getElementById('field').classList.contains('editing') && document.hasFocus()"


def web_hwnds(hwnd):
    """The visible input windows of the WebViews in window `hwnd`, as (handle, left, top, right, bottom)."""
    user32, found = ctypes.windll.user32, []

    @ctypes.WINFUNCTYPE(ctypes.c_int, ctypes.c_void_p, ctypes.c_void_p)
    def each(child, _):
        name, rect = ctypes.create_unicode_buffer(64), (ctypes.c_long * 4)()
        user32.GetClassNameW(ctypes.c_void_p(child), name, 64)
        if name.value == "Chrome_RenderWidgetHostHWND" and user32.IsWindowVisible(ctypes.c_void_p(child)):
            user32.GetWindowRect(ctypes.c_void_p(child), rect)
            found.append((child, *rect))
        return 1

    user32.EnumChildWindows(ctypes.c_void_p(hwnd), each, None)
    return found


class TabClickTest(unittest.TestCase):
    def test_a_click_on_a_tab_after_the_address_was_left_for_the_page(self):
        with Sprig(WORLD) as s:
            left, right = (s.call("tab.new", url=f"data:text/html,<title>{t}</title>") for t in ("Left", "Right"))
            s.call("tab.activate", id=left)

            def click(hwnd, x, y):
                mouse(hwnd, WM_LBUTTONDOWN, x, y, True)
                mouse(hwnd, WM_LBUTTONUP, x, y)

            def strip(js):
                return s.call("eval", target="chrome", js=js)

            # The strip is the topmost WebView, the page the one under it.
            hwnds = s.wait_for(lambda: (lambda w: w if len(w) == 2 else None)(
                sorted(web_hwnds(s.call("state")["split"]["hwnd"]), key=lambda w: w[2])))
            (strip_hwnd, *_), (page_hwnd, *_) = hwnds

            s.call("cmd", id="focus-address")
            s.wait_for(lambda: strip(EDITING))
            click(page_hwnd, 200, 200)
            s.wait_for(lambda: not strip(EDITING))

            # Were the field to take focus back, the left tab would widen over this point.
            x, y = s.wait_for(lambda: strip(
                f"(() => {{ const r = document.querySelector('.tab[data-id=\"{right}\"]').getBoundingClientRect();"
                " return [(r.left + r.width / 3) * devicePixelRatio, (r.top + r.height / 2) * devicePixelRatio]; })()"))
            click(strip_hwnd, int(x), int(y))
            s.wait_for(lambda: [t["id"] for t in s.call("state")["tabs"] if t["active"]] == [right], timeout=5)
            self.assertFalse(strip(EDITING), "the address field was opened")


if __name__ == "__main__":
    unittest.main(verbosity=2)
