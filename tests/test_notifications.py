"""Site notifications in the real app: shown as Sprig's own toasts, and a click brings up the tab
that sent it, where the page hears the click.

    python tests/test_notifications.py

Windows can't be made to click a toast, so `notification.click` stands in for the toast's
Activated handler: it posts the same event the click would.
"""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, check, open_page, page

WORLD = "smoke-notif"
SENDER = ("text/html", "<!doctype html><title>Sender</title><p>sender")
OTHER = ("text/html", "<!doctype html><title>Other</title><p>other")
NOTIFY = """window.__ev = []; window.__n = new Notification('Hello', { body: 'from the sender' });
  for (const k of ['show', 'click', 'close', 'error']) __n.addEventListener(k, () => __ev.push(k)); 0"""


def active(s):
    return next(t["id"] for t in s.call("state")["tabs"] if t["active"])


def events(s):
    return page(s, "JSON.stringify(window.__ev || null)")


def main():
    with PageServer({"/s": SENDER, "/o": OTHER}) as srv:
        with Sprig(WORLD) as s:
            s.call("internal", message={"cmd": "site-set", "host": "localhost", "kind": "notifications", "decision": "allow"})
            open_page(s, srv.url("/s", host="localhost"))
            sender = active(s)
            page(s, NOTIFY)
            check(s.wait_for(lambda: events(s) == '["show"]' or None, timeout=5), f"the page hears its notification shown ({events(s)})")

            other = s.call("tab.new", url=srv.url("/o", host="localhost"))
            s.call("tab.activate", id=other)
            check(active(s) == other, "another tab is in front")
            s.call("notification.click")
            check(s.wait_for(lambda: active(s) == sender or None, timeout=5), "a click brings up the tab that sent it")
            check(s.wait_for(lambda: events(s) == '["show","click"]' or None, timeout=5), f"the page hears the click ({events(s)})")
            try:
                s.call("notification.click")
                check(False, "a clicked notification is gone")
            except Exception:
                check(True, "a clicked notification is gone")

            page(s, NOTIFY)
            s.wait_for(lambda: events(s) == '["show"]' or None, timeout=5)
            page(s, "__n.close(), 0")
            try:
                time.sleep(0.5)
                s.call("notification.click")
                check(False, "one the page closes is gone too")
            except Exception:
                check(True, "one the page closes is gone too")
    print("test_notifications: all checks passed")


if __name__ == "__main__":
    main()
