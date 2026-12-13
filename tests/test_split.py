"""Split view against the real app (world smoke-split). Standard library only.

    python tests/test_split.py
"""
import ctypes
import os
import sys
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig  # noqa: E402

WORLD = "smoke-split"
WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, MK_LBUTTON = 0x0200, 0x0201, 0x0202, 0x0001


try:
    # Posted mouse coordinates are scaled by the sender's DPI awareness; send them in physical pixels.
    ctypes.windll.shcore.SetProcessDpiAwareness(2)
except (AttributeError, OSError):
    pass


def mouse(hwnd, msg, x, y, down=False):
    lparam = (y & 0xFFFF) << 16 | (x & 0xFFFF)
    ctypes.windll.user32.PostMessageW(hwnd, msg, MK_LBUTTON if down else 0, lparam)


class GUITHREADINFO(ctypes.Structure):
    _fields_ = [("cbSize", ctypes.c_uint32), ("flags", ctypes.c_uint32)] + [
        (n, ctypes.c_void_p) for n in ("active", "focus", "capture", "menuowner", "movesize", "caret")
    ] + [("rcCaret", ctypes.c_long * 4)]


def capture_of(hwnd):
    """The window holding mouse capture on `hwnd`'s UI thread, or None."""
    thread = ctypes.windll.user32.GetWindowThreadProcessId(ctypes.c_void_p(hwnd), None)
    info = GUITHREADINFO(cbSize=ctypes.sizeof(GUITHREADINFO))
    ctypes.windll.user32.GetGUIThreadInfo(thread, ctypes.byref(info))
    return info.capture


class SplitTest(unittest.TestCase):
    s = None

    @classmethod
    def setUpClass(cls):
        cls.s = Sprig(WORLD).start()

    @classmethod
    def tearDownClass(cls):
        if cls.s:
            cls.s.stop()

    # ---- helpers ----

    def state(self):
        return self.s.call("state")

    def tabs(self):
        return self.state()["tabs"]

    def split(self):
        return self.state()["split"]

    def settled(self, pair=True):
        """Waits until the pair (or the single page) has native bounds that match the layout."""
        def check():
            sp = self.split()
            if not pair:
                v = sp["views"].get(str(sp["active"]))
                return sp if v and v["bounds"] == sp["content"] and sp["pair"] is None else None
            if not sp["pair"]:
                return None
            l, r = (sp["views"].get(str(sp["pair"][k])) for k in ("left", "right"))
            if not (l and r and l["bounds"] and r["bounds"] and l["visible"] and r["visible"]):
                return None
            cx, cy, cw, ch = sp["content"]
            if l["bounds"][0] != cx or r["bounds"][0] + r["bounds"][2] != cx + cw:
                return None
            return sp
        return self.s.wait_for(check, timeout=20)

    def fresh_pair(self):
        """Closes everything, opens two tabs and splits them with the tab menu entry."""
        for t in self.tabs()[1:]:
            self.s.call("tab.close", id=t["id"])
        self.s.call("cmd", id="split-close")
        a = self.s.call("tab.new", url="sprig://settings")
        b = self.s.call("tab.new", url="https://example.com/")
        self.s.call("ui", message={"cmd": "tab-menu", "id": a, "action": "split-next"})
        return a, b

    # ---- tests ----

    def test_1_split_fills_the_content_area_without_overlap(self):
        a, b = self.fresh_pair()
        sp = self.settled()
        self.assertEqual((sp["pair"]["left"], sp["pair"]["right"]), (a, b))
        cx, cy, cw, ch = sp["content"]
        lx, ly, lw, lh = sp["views"][str(a)]["bounds"]
        rx, ry, rw, rh = sp["views"][str(b)]["bounds"]
        self.assertEqual((lx, rx + rw), (cx, cx + cw))
        self.assertEqual((ly, lh, ry, rh), (cy, ch, cy, ch))
        self.assertLess(lx + lw, rx, "the two pages overlap")
        self.assertEqual(rx - (lx + lw), sp["divider"][2], "the gap is the divider")
        self.assertAlmostEqual(lw / (cw - sp["divider"][2]), sp["pair"]["ratio"], delta=0.01)
        strip = {t["id"]: t for t in self.tabs()}
        self.assertTrue(strip[a]["has_view"] and strip[b]["has_view"])
        # The gap is painted in the theme's hairline colour, not left white.
        dx, dy, dw, dh = sp["divider"]
        theme = self.s.call("eval", target="chrome", js="document.documentElement.dataset.theme")
        user32, gdi32 = ctypes.windll.user32, ctypes.windll.gdi32
        user32.GetDC.restype = ctypes.c_void_p
        gdi32.GetPixel.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int]
        user32.ReleaseDC.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        want = (0x3d, 0x3d, 0x40) if theme == "dark" else (0xda, 0xdc, 0xe0)

        def colour():
            dc = user32.GetDC(ctypes.c_void_p(sp["hwnd"]))
            px = gdi32.GetPixel(dc, dx + dw // 2, dy + dh // 2)
            user32.ReleaseDC(ctypes.c_void_p(sp["hwnd"]), dc)
            return (px & 0xFF, px >> 8 & 0xFF, px >> 16 & 0xFF)

        # The layout pass paints the gap; allow a moment for it to land before reading.
        try:
            self.s.wait_for(lambda: colour() == want, timeout=5)
        except Exception:
            self.fail(f"divider colour in the {theme} theme is {colour()}, not {want}")

    def test_2_focus_switching_routes_nav_to_the_focused_side(self):
        a, b = self.fresh_pair()
        self.settled()
        self.s.call("cmd", id="split-focus-left")
        self.assertEqual(self.split()["active"], a)
        self.s.call("nav", url="https://example.org/left")
        urls = {t["id"]: t["url"] for t in self.tabs()}
        self.assertEqual(urls[a], "https://example.org/left")
        self.assertEqual(urls[b], "https://example.com/")
        self.s.call("cmd", id="split-focus-right")
        self.assertEqual(self.split()["active"], b)
        self.s.call("nav", url="https://example.net/right")
        urls = {t["id"]: t["url"] for t in self.tabs()}
        self.assertEqual(urls[a], "https://example.org/left")
        self.assertEqual(urls[b], "https://example.net/right")
        self.settled()

    def test_3_dragging_the_divider_moves_the_bounds_and_clamps(self):
        a, b = self.fresh_pair()
        sp = self.settled()
        hwnd = sp["hwnd"]
        dx, dy, dw, dh = sp["divider"]
        x0, y = dx + dw // 2, dy + dh // 2
        cx, _, cw, _ = sp["content"]
        lw0 = sp["views"][str(a)]["bounds"][2]

        def drag(to):
            mouse(hwnd, WM_MOUSEMOVE, x0, y)
            mouse(hwnd, WM_LBUTTONDOWN, x0, y, True)
            for step in range(1, 5):
                mouse(hwnd, WM_MOUSEMOVE, x0 + (to - x0) * step // 4, y, True)
            mouse(hwnd, WM_LBUTTONUP, to, y)

        target = cx + int(cw * 0.35)
        drag(target)
        sp = self.s.wait_for(lambda: (lambda v: v if v["views"][str(a)]["bounds"][2] != lw0 else None)(self.split()), timeout=10)
        lw = sp["views"][str(a)]["bounds"][2]
        self.assertLess(abs(lw + (sp["divider"][2]) / 2 - (target - cx)), 3)
        self.assertLess(lw, lw0)
        sp = self.settled()
        l, r = sp["views"][str(a)]["bounds"], sp["views"][str(b)]["bounds"]
        self.assertEqual(r[0] + r[2], cx + cw)
        self.assertLess(l[0] + l[2], r[0])

        # Dragging past either end stops at 20% and 80%.
        dx, dy, dw, dh = sp["divider"]
        x0 = dx + dw // 2
        drag(cx + 2)
        sp = self.s.wait_for(lambda: (lambda v: v if abs(v["pair"]["ratio"] - 0.2) < 1e-6 else None)(self.split()), timeout=10)
        dx, dy, dw, dh = self.settled()["divider"]
        x0 = dx + dw // 2
        drag(cx + cw - 2)
        self.s.wait_for(lambda: (lambda v: v if abs(v["pair"]["ratio"] - 0.8) < 1e-6 else None)(self.split()), timeout=10)

    def test_3b_the_divider_holds_mouse_capture_while_dragged(self):
        # The pages are child windows; without capture a drag stops once the pointer enters one.
        self.fresh_pair()
        sp = self.settled()
        hwnd = sp["hwnd"]
        dx, dy, dw, dh = sp["divider"]
        x0, y = dx + dw // 2, dy + dh // 2
        mouse(hwnd, WM_MOUSEMOVE, x0, y)
        mouse(hwnd, WM_LBUTTONDOWN, x0, y, True)
        self.s.wait_for(lambda: capture_of(hwnd) == hwnd, timeout=5)
        mouse(hwnd, WM_LBUTTONUP, x0, y)
        self.s.wait_for(lambda: capture_of(hwnd) is None, timeout=5)

    def test_4_unsplit_restores_one_full_size_view(self):
        a, b = self.fresh_pair()
        self.settled()
        self.s.call("cmd", id="split-focus-left")
        self.s.call("cmd", id="split-close")
        sp = self.settled(pair=False)
        self.assertEqual(sp["active"], a)
        self.assertFalse(sp["views"][str(b)]["visible"])
        self.assertTrue(sp["views"][str(a)]["visible"])
        tabs = {t["id"] for t in self.tabs()}
        self.assertTrue({a, b} <= tabs)

    def test_5_closing_either_side_unsplits(self):
        for victim_side in ("right", "left"):
            a, b = self.fresh_pair()
            self.settled()
            keep, victim = (a, b) if victim_side == "right" else (b, a)
            self.s.call("tab.close", id=victim)
            sp = self.s.wait_for(lambda: (lambda v: v if v["pair"] is None else None)(self.split()), timeout=10)
            self.assertEqual(sp["active"], keep)
            self.settled(pair=False)

    def test_6_split_new_command_and_tab_strip_flags(self):
        for t in self.tabs()[1:]:
            self.s.call("tab.close", id=t["id"])
        self.s.call("cmd", id="split-close")
        first = self.tabs()[0]["id"]
        self.s.call("cmd", id="split-new")
        sp = self.settled()
        self.assertEqual(sp["pair"]["left"], first)
        self.assertEqual(sp["active"], sp["pair"]["right"], "the new tab takes focus")
        self.assertEqual(len(self.tabs()), 2)
        js = "[...document.querySelectorAll('.tab')].map(e => e.className.split(' ').filter(c => ['split', 'spl', 'spr'].includes(c)).join('+')).join(',') + '|' + document.querySelectorAll('.splitbar.focus:not([hidden])').length"
        def strip():
            return self.s.call("eval", target="chrome", js=js)
        self.assertEqual(self.s.wait_for(lambda: strip() == "split+spl,split+spr|1" and strip(), timeout=10), "split+spl,split+spr|1")

    def test_7_restart_restores_the_pair(self):
        a, b = self.fresh_pair()
        sp = self.settled()
        hwnd = sp["hwnd"]
        dx, dy, dw, dh = sp["divider"]
        x0, y = dx + dw // 2, dy + dh // 2
        cx, _, cw, _ = sp["content"]
        to = cx + int(cw * 0.65)
        mouse(hwnd, WM_MOUSEMOVE, x0, y)
        mouse(hwnd, WM_LBUTTONDOWN, x0, y, True)
        mouse(hwnd, WM_MOUSEMOVE, to, y, True)
        mouse(hwnd, WM_LBUTTONUP, to, y)
        sp = self.s.wait_for(lambda: (lambda v: v if abs(v["pair"]["ratio"] - 0.5) > 0.05 else None)(self.split()), timeout=10)
        ratio = sp["pair"]["ratio"]
        order = [t["id"] for t in self.tabs()]
        left_index, right_index = order.index(a), order.index(b)
        self.s.stop()

        again = Sprig(WORLD, wipe=False).start()
        try:
            st = again.call("state")
            order2 = [t["id"] for t in st["tabs"]]
            pair = st["split"]["pair"]
            self.assertIsNotNone(pair, "the split was not restored")
            self.assertEqual((order2.index(pair["left"]), order2.index(pair["right"])), (left_index, right_index))
            self.assertAlmostEqual(pair["ratio"], ratio, places=3)

            def both_native():
                sp2 = again.call("state")["split"]
                l, r = (sp2["views"].get(str(sp2["pair"][k])) for k in ("left", "right"))
                return sp2 if l and r and l["visible"] and r["visible"] and l["bounds"][0] + l["bounds"][2] < r["bounds"][0] else None

            again.wait_for(both_native, timeout=20)
        finally:
            again.stop()
        SplitTest.s = None


if __name__ == "__main__":
    unittest.main(verbosity=2)
