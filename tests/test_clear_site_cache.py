"""Clear browsing data > Site offline caches empties a site's Cache Storage and unregisters its
service worker, but keeps its cookies and local storage, so the user stays signed in.

    python tests/test_clear_site_cache.py

A local page stands in for such a site: it registers a service worker, stores a response in
Cache Storage, and sets a cookie and a local storage entry as a sign-in would.
"""
import glob
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from page_fixtures import PageServer, check, wait_loaded
from sprig_bench import Sprig, data_dir

WORLD = "smoke-clear-site-cache"

PAGE = """<!doctype html><title>Cache Site</title><body><script>
(async () => {
  if (!localStorage.getItem('session')) {
    document.cookie = 'session=kept; max-age=86400';
    localStorage.setItem('session', 'kept');
    await navigator.serviceWorker.register('/sw.js');
    await navigator.serviceWorker.ready;
    const cache = await caches.open('offline');
    await cache.put('/offline.txt', new Response('x'.repeat(100000)));
  }
  document.body.insertAdjacentHTML('beforeend', '<p id="ready">ready</p>');
})();
</script></body>"""

SW = "self.addEventListener('install', () => self.skipWaiting());"

STATE = """(async () => JSON.stringify({
  ready: !!document.getElementById('ready'),
  cached: !!(await caches.match('/offline.txt')),
  workers: (await navigator.serviceWorker.getRegistrations()).length,
  cookie: document.cookie,
  local: localStorage.getItem('session'),
}))()"""


def state(s):
    """The page's caches, workers and sign-in, read with Runtime.evaluate so the promise is awaited."""
    reply = s.call("cdp", method="Runtime.evaluate", params={"expression": STATE, "awaitPromise": True, "returnByValue": True})
    raw = (reply or {}).get("result", {}).get("value")
    return json.loads(raw) if isinstance(raw, str) else {}


def cache_indexes():
    pattern = os.path.join(data_dir(WORLD), "profiles", "Default", "spaces", "*", "EBWebView", "Default",
                           "Service Worker", "CacheStorage", "*", "index.txt")
    return glob.glob(pattern)


def main():
    routes = {"/app.html": ("text/html", PAGE), "/sw.js": ("text/javascript", SW)}
    with PageServer(routes) as srv:
        url = srv.url("/app.html", host="localhost")
        s = Sprig(WORLD).start()
        try:
            tab = s.call("tab.new", url=url)
            s.call("tab.activate", id=tab)
            wait_loaded(s, "localhost")
            s.wait_for(lambda: state(s).get("cached") and state(s).get("workers") == 1, timeout=20)
            check(True, "the site has a cache and a service worker")
            # Chromium writes a cache's index.txt a few seconds after the cache changes.
            s.wait_for(lambda: len(cache_indexes()) > 0, timeout=30)
            check(True, "its Cache Storage is on disk")

            s.call("internal", message={"cmd": "clear-data", "range": "all", "kinds": {"site_cache": True}})
            # An open page keeps listing the cache's name until the browser restarts, so the check is
            # on its files and entries (caches.match, unlike caches.open, creates nothing).
            s.wait_for(lambda: not cache_indexes(), timeout=20)
            check(True, "its Cache Storage files are deleted")
            after = state(s)
            check(after.get("cached") is False, f"its cached response is gone: {after}")
            check(after.get("workers") == 0, f"its service worker is unregistered: {after}")
            check("session=kept" in after.get("cookie", ""), f"its cookie stays: {after}")
            check(after.get("local") == "kept", f"its local storage stays: {after}")
        finally:
            s.stop()
    print("ok")


if __name__ == "__main__":
    main()
