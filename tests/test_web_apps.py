"""Web apps against the real app: install from a page, the app window's taskbar identity and
Start menu shortcut, links leaving the app, relaunch from the session and from a pinned button
(`--app-id`), a second start forwarding to the running app, closing the app, and removal with
an open Settings page following along.

    python tests/test_web_apps.py

SPRIG_EXE selects the executable. The world is a throwaway data folder; shortcuts go to its
own start-menu folder, never the user's Start menu.
"""
import ctypes
import ctypes.wintypes as wt
import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from page_fixtures import PageServer, check, page, png_bytes, settle, wait_loaded
from sprig_bench import Sprig, data_dir

WORLD = "smoke-webapps"
PROFILE = os.path.join(data_dir(WORLD), "profiles", "Default")

APP_HTML = """<!doctype html><title>(3) Fixture App</title>
<link rel="icon" sizes="64x64" href="/icon.png">
<link rel="manifest" href="/manifest.json">
<p id="fixture">app page</p>"""
MANIFEST = '{"name":"Fixture","icons":[{"src":"big.png","sizes":"192x192","type":"image/png"}]}'
OTHER_HTML = "<!doctype html><title>Other origin</title><p>other</p>"


def windows(s):
    return s.call("windows")


def app_windows(s):
    return [w for w in windows(s) if w["app"]]


def browser_urls(s):
    return [t["url"] for w in windows(s) if not w["app"] for t in w["tabs"]]


def read_json(name):
    import json
    path = os.path.join(PROFILE, name)
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else None


# ---- the window's AppUserModel ID, read the way the taskbar does ----

class PROPERTYKEY(ctypes.Structure):
    _fields_ = [("fmtid", ctypes.c_byte * 16), ("pid", wt.DWORD)]


def _guid(text):
    import uuid
    return (ctypes.c_byte * 16).from_buffer_copy(uuid.UUID(text).bytes_le)


def window_aumid(pid, title_part):
    user32, shell32 = ctypes.windll.user32, ctypes.windll.shell32
    ctypes.windll.ole32.CoInitialize(None)
    found = []

    @ctypes.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def each(hwnd, _):
        owner = wt.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        buf = ctypes.create_unicode_buffer(512)
        user32.GetWindowTextW(hwnd, buf, 512)
        if owner.value == pid and title_part in buf.value and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumWindows(each, 0)
    if not found:
        return None
    store = ctypes.c_void_p()
    iid = _guid("886d8eeb-8cf2-4446-8d02-cdba1dbdcf99")  # IPropertyStore
    shell32.SHGetPropertyStoreForWindow.argtypes = [wt.HWND, ctypes.c_void_p, ctypes.POINTER(ctypes.c_void_p)]
    if shell32.SHGetPropertyStoreForWindow(found[0], ctypes.byref(iid), ctypes.byref(store)) != 0:
        return None
    vtable = ctypes.cast(ctypes.cast(store, ctypes.POINTER(ctypes.c_void_p))[0], ctypes.POINTER(ctypes.c_void_p))
    get_value = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.POINTER(PROPERTYKEY), ctypes.c_void_p)(vtable[5])
    key = PROPERTYKEY(_guid("9f4c2855-9f79-4b39-a8d0-e1d42de1d5f3"), 5)  # PKEY_AppUserModel_ID
    variant = (ctypes.c_byte * 24)()
    if get_value(store, ctypes.byref(key), variant) != 0:
        return None
    vt = ctypes.c_ushort.from_buffer(variant).value
    if vt != 31:  # VT_LPWSTR
        return None
    return ctypes.wstring_at(ctypes.c_void_p.from_buffer(variant, 8).value)


def shortcut_args(path):
    script = f"$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{path}'); $s.Arguments"
    return subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True).stdout.strip()


def main():
    routes = {
        "/app.html": ("text/html", APP_HTML),
        "/manifest.json": ("application/manifest+json", MANIFEST),
        "/icon.png": ("image/png", png_bytes(64, 64, (200, 40, 40))),
        "/big.png": ("image/png", png_bytes(192, 192, (40, 160, 60))),
        "/other.html": ("text/html", OTHER_HTML),
    }
    with PageServer(routes) as srv:
        app_url = srv.url("/app.html", host="localhost")
        other_url = srv.url("/other.html")  # 127.0.0.1: another origin

        # ---- install ----
        s = Sprig(WORLD).start()
        try:
            tab = s.call("tab.new", url=app_url)
            s.call("tab.activate", id=tab)
            wait_loaded(s, "localhost")
            s.call("ui", message={"cmd": "app-install-start"})
            settle(1.0)
            s.call("ui", message={"cmd": "app-install", "name": ""})
            apps = s.wait_for(lambda: app_windows(s))
            app = apps[0]
            check(app["app"] == "fixture-app", f"the app id comes from the page's name without its unread count ({app['app']})")
            check([t["url"] for t in app["tabs"]] == [app_url], "the app window holds the app page alone")
            check(app_url not in browser_urls(s), "the page moved out of the browser window")
            stored = read_json("apps.json")["apps"]
            check(stored == [{"id": "fixture-app", "name": "Fixture App", "url": app_url, "space": "Personal"}], "apps.json records the app")
            ico = os.path.join(PROFILE, "apps", "fixture-app.ico")
            lnk = os.path.join(PROFILE, "start-menu", "Fixture App.lnk")
            s.wait_for(lambda: os.path.exists(ico) and os.path.exists(lnk), timeout=15)
            with open(ico, "rb") as f:
                head = f.read(6)
            check(head[:4] == b"\0\0\1\0" and head[4] == 6, "the .ico holds six sizes")
            check(shortcut_args(lnk) == "--app-id=fixture-app", "the shortcut relaunches the app")
            aumid = s.wait_for(lambda: window_aumid(s.proc.pid, "Fixture App"), timeout=10)
            check(aumid.endswith(".App.fixture-app"), f"the app window has its own taskbar identity ({aumid})")
            browser_aumid = window_aumid(s.proc.pid, "Sprig")
            check(browser_aumid and browser_aumid != aumid and aumid.startswith(browser_aumid), "the browser keeps the profile's identity")

            # ---- links leave the app ----
            s.call("window.focus", id=app["id"])
            s.call("eval", js=f"location.href = {other_url!r}; 0")
            s.wait_for(lambda: other_url in browser_urls(s))
            app = app_windows(s)[0]
            check([t["url"] for t in app["tabs"]] == [app_url], "a link to another site is cancelled in the app")
            front = [w for w in windows(s) if w["current"]][0]
            check(not front["app"], "the browser window comes to the front for the link")
            s.call("window.focus", id=app["id"])
            check(s.call("eval", js="document.getElementById('fixture') ? 1 : 0") == 1, "the app page stays loaded")
            s.call("eval", js="window.open('https://example.org/'); 0")
            s.wait_for(lambda: any("example.org" in u for u in browser_urls(s)))
            check(len(app_windows(s)[0]["tabs"]) == 1, "a new window from the app opens as a browser tab")
            s.call("window.focus", id=app["id"])
            s.call("cmd", id="new-tab")
            s.wait_for(lambda: [w for w in windows(s) if w["current"]][0]["app"] is None)
            check(len(app_windows(s)[0]["tabs"]) == 1, "Ctrl+T in the app opens the tab in the browser")
        finally:
            s.stop()
        session = read_json("session.json")
        check(session["apps"] == ["fixture-app"], "the session records the open app")

        # ---- the next normal start reopens it ----
        s = Sprig(WORLD, wipe=False).start()
        try:
            s.wait_for(lambda: app_windows(s))
            check(len(windows(s)) == 2, "browser and app windows come back")
        finally:
            s.stop()

        # ---- a pinned button: only the app ----
        before = read_json("session.json")
        s = Sprig(WORLD, wipe=False, args=["--app-id=fixture-app"]).start()
        try:
            ws = s.wait_for(lambda: windows(s) if windows(s)[0]["app"] else None)
            check(len(ws) == 1 and ws[0]["app"] == "fixture-app", "--app-id opens only the app window")
            # A second start for the same app goes to the running one.
            subprocess.run([s.exe, "--app-id=fixture-app"], env=dict(os.environ, SPRIG_PROBE=WORLD), timeout=20)
            settle(1.5)
            check(len(windows(s)) == 1, "a second start brings the running app forward")
        finally:
            s.stop()
        after = read_json("session.json")
        check(after["spaces"] == before["spaces"] and after["windows"] == before["windows"], "the saved browser windows stay untouched")
        check(after["apps"] == ["fixture-app"], "quitting with the app open keeps it for the next start")

        # ---- closing the app's only window: it does not come back ----
        s = Sprig(WORLD, wipe=False, args=["--app-id=fixture-app"]).start()
        s.wait_for(lambda: app_windows(s))
        s.call("window.close")
        s.proc.wait(timeout=15)
        closed = read_json("session.json")
        check(closed["apps"] == [], "a closed app is not reopened")
        check(closed["spaces"] == before["spaces"] and closed["windows"] == before["windows"], "closing the app keeps the saved browser windows")

        s = Sprig(WORLD, wipe=False, args=["--app-id=fixture-app"]).start()
        try:
            s.wait_for(lambda: app_windows(s))
            s.call("eval", js=f"location.href = {other_url!r}; 0")
            s.wait_for(lambda: other_url in browser_urls(s))
            saved = [t["url"] for t in before["spaces"][0]["tabs"]]
            restored = browser_urls(s)
            check(saved and all(u in restored for u in saved), "the first browser window brings the saved session back")
            # Close the browser window, then the app, which is now the last window.
            browser = [w for w in windows(s) if not w["app"]][0]
            s.call("window.close", id=browser["id"])
            s.wait_for(lambda: len(windows(s)) == 1)
            s.call("window.close")
            s.proc.wait(timeout=15)
        finally:
            s.stop()
        last = read_json("session.json")
        check(last["apps"] == [] and all(not sp["tabs"] for sp in last["spaces"]), "an app closed last is neither reopened nor saved as a tab")

        # ---- remove ----
        s = Sprig(WORLD, wipe=False).start()
        try:
            check(not app_windows(s), "a normal start after closing the app opens no app window")
            # Messages sent straight to Rust, so only its push can change the open Settings page.
            settings = s.call("tab.new", url="sprig://settings#apps")
            s.call("tab.activate", id=settings)
            names = "[...document.querySelectorAll('.app-name')].map(e => e.textContent)"
            s.wait_for(lambda: page(s, names) == ["Fixture App"], timeout=10)
            s.call("internal", message={"cmd": "app-rename", "id": "fixture-app", "name": "Renamed App"})
            s.wait_for(lambda: page(s, names) == ["Renamed App"], timeout=10)
            check(True, "an open Settings page shows the new name without a reload")
            s.call("internal", message={"cmd": "app-remove", "id": "fixture-app"})
            s.wait_for(lambda: read_json("apps.json")["apps"] == [])
            s.wait_for(lambda: page(s, names) == [], timeout=10)
            check(True, "an open Settings page drops the removed app without a reload")
            check(not os.path.exists(lnk) and not os.path.exists(ico), "removing forgets the app and deletes its shortcut and icon")
        finally:
            s.stop()
    print("test_web_apps: all checks passed")


if __name__ == "__main__":
    main()
