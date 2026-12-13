"""Site permissions in the real app: an answer is kept for the site, across restarts.

    python tests/test_site_permissions.py

`navigator.storage.persist()` is what WhatsApp Web asks for on every load. WebView2 has no kind
for it, so it comes as "storage and other"; it must be answerable for good like any named kind.
"""
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, check, data_file, open_page, page

WORLD = "smoke-perms"
PAGE = ("text/html", "<!doctype html><title>p</title><p>p")
ASK = "navigator.storage.persist().then(r => window.__r = r), 0"


def wait_prompt(s, timeout=5):
    end = time.time() + timeout
    while time.time() < end:
        p = s.call("state").get("prompt")
        if p:
            return p
        time.sleep(0.2)
    return None


NOTIF = "Notification.permission"


def reload_state(s):
    """Notification.permission as the page reads it right after a reload."""
    page(s, "location.reload(), 0")
    time.sleep(1.5)
    return page(s, NOTIF)

def main():
    with PageServer({"/p": PAGE}) as srv:
        url = srv.url("/p", host="localhost")
        with Sprig(WORLD) as s:
            open_page(s, url)
            page(s, ASK)
            p = wait_prompt(s)
            check(p is not None and p["kind"] == "storage and other", f"storage.persist() asks as 'storage and other' ({p})")
            s.call("eval", target="chrome", js=f"window.SprigUI.post({{cmd:'permission', id:{p['id']}, allow:true}}), 0")
            s.wait_for(lambda: page(s, "window.__r === true") or None, timeout=5)
            check(True, "allowing it answers the page")
            saved = data_file(s, "permissions.json") or {}
            check(saved.get("sites", {}).get("localhost", {}).get("storage and other") == "allow", f"the answer is kept for the site ({saved})")

            # Allowing notifications from the site card: the page reads them as granted on load,
            # without asking (what WhatsApp Web checks before showing "notifications are off").
            s.call("internal", message={"cmd": "site-set", "host": "localhost", "kind": "notifications", "decision": "allow"})
            check(reload_state(s) == "granted", "an allowed site reads notifications as granted on load")

        with Sprig(WORLD, wipe=False) as s:
            open_page(s, url)
            page(s, ASK)
            check(wait_prompt(s, 3) is None, "after a restart the site gets its answer without a prompt")
            s.wait_for(lambda: page(s, "window.__r === true") or None, timeout=5)
            check(True, "and the page is told yes")
            check(page(s, NOTIF) == "granted", "notifications still read as granted after a restart")
            s.call("internal", message={"cmd": "site-set", "host": "localhost", "kind": "notifications", "decision": "ask"})
            check(reload_state(s) == "default", "set back to Ask, the page reads them as not decided")

        # Answers kept before Sprig wrote them into the browser profile reach it on the next start.
        path = os.path.join(os.environ["LOCALAPPDATA"], f"Sprig ({WORLD})", "profiles", "Default", "permissions.json")
        json.dump({"defaults": {}, "sites": {"127.0.0.1": {"notifications": "allow"}}}, open(path, "w", encoding="utf-8"))
        with Sprig(WORLD, wipe=False) as s:
            open_page(s, srv.url("/p"))
            check(s.wait_for(lambda: reload_state(s) == "granted" or None, timeout=10), "an answer from permissions.json is in effect after a restart")
    print("test_site_permissions: all checks passed")


if __name__ == "__main__":
    main()
