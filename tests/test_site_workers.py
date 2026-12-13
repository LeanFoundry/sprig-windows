"""A site's service and shared workers keep working when its page is reloaded, closed and opened
again, or moved into an app window. Telegram Web stalled on a blank page in every one of those
cases while the browser's own pages were served through wry's custom protocol, which routed the
workers' requests through the tab.

    python tests/test_site_workers.py

A local page stands in for such a site: it registers a service worker that answers its own
address and starts a shared worker, and it only shows its text once both answered.
"""
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from page_fixtures import PageServer, check, page, wait_loaded
from sprig_bench import Sprig

WORLD = "smoke-workers"

PAGE = """<!doctype html><title>Worker Site</title><body><script>
(async () => {
  await navigator.serviceWorker.register('/sw.js');
  await navigator.serviceWorker.ready;
  if (!navigator.serviceWorker.controller) {
    await new Promise((resolve) => navigator.serviceWorker.addEventListener('controllerchange', resolve, { once: true }));
  }
  const fromSw = await (await fetch('/sw-ping')).text();
  const shared = new SharedWorker('/shared.js');
  const fromShared = await new Promise((resolve) => {
    shared.port.onmessage = (e) => resolve(e.data);
    shared.port.postMessage('ping');
  });
  document.body.insertAdjacentHTML('beforeend', '<p id="ready">' + fromSw + ' ' + fromShared + '</p>');
})();
</script></body>"""

SW = """self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', (e) => {
  if (new URL(e.request.url).pathname === '/sw-ping') e.respondWith(new Response('sw-ok'));
});"""

SHARED = """onconnect = (e) => {
  const port = e.ports[0];
  port.onmessage = () => fetch('/data.txt').then((r) => r.text()).then((t) => port.postMessage(t));
};"""

READY = "(document.getElementById('ready') || {}).textContent || ''"


def ready(s, timeout=15):
    return s.wait_for(lambda: page(s, READY) == "sw-ok shared-ok", timeout=timeout)


def main():
    routes = {
        "/app.html": ("text/html", PAGE),
        "/sw.js": ("text/javascript", SW),
        "/shared.js": ("text/javascript", SHARED),
        "/data.txt": ("text/plain", "shared-ok"),
    }
    with PageServer(routes) as srv:
        url = srv.url("/app.html", host="localhost")
        s = Sprig(WORLD).start()
        try:
            tab = s.call("tab.new", url=url)
            s.call("tab.activate", id=tab)
            wait_loaded(s, "localhost")
            ready(s)
            check(True, "the first load reaches its service and shared workers")

            s.call("cmd", id="reload")
            ready(s)
            check(True, "a reload reaches them again")

            s.call("tab.close", id=tab)
            tab = s.call("tab.new", url=url)
            s.call("tab.activate", id=tab)
            ready(s)
            check(True, "the page opened again after its tab closed reaches them")

            s.call("ui", message={"cmd": "app-install-start"})
            time.sleep(1)
            s.call("ui", message={"cmd": "app-install", "name": "Worker Site"})
            s.wait_for(lambda: any(w["app"] for w in s.call("windows")))
            ready(s)
            check(True, "the page moved into an app window reaches them")

            internal = [w for w in s.call("windows") if not w["app"]][0]
            s.call("window.focus", id=internal["id"])
            settings = s.call("tab.new", url="sprig://settings")
            s.call("tab.activate", id=settings)
            s.wait_for(lambda: page(s, "document.styleSheets.length > 0 && document.body.innerText.length > 0"), timeout=10)
            check(True, "the browser's own pages still load with their styles")
        finally:
            s.stop()
    print("test_site_workers: all checks passed")


if __name__ == "__main__":
    main()
