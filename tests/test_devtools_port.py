"""The DevTools port (`--remote-debugging-port`) as tools use it.

    python tests/test_devtools_port.py

Sprig answers on the port itself (cdp.rs): every page a tool opens is a real tab in the strip,
closing a target closes its tab, and pages of every space are one browser to the tool. The
browser connection is driven over a plain WebSocket, the way Playwright's connectOverCDP and
Puppeteer use it: `Target.createTarget`, flattened sessions, `Target.closeTarget`.
"""
import base64
import json
import os
import socket
import struct
import sys
import time
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, check

WORLD = "smoke-devtools"
PORT = 9431


def http(path, method="GET", headers=None):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=method, headers=headers or {})
    with urllib.request.urlopen(req, timeout=40) as r:
        body = r.read().decode()
    return json.loads(body) if body.startswith(("{", "[")) else body


def http_status(path, headers):
    try:
        http(path, headers=headers)
        return 200
    except urllib.error.HTTPError as e:
        return e.code


class Cdp:
    """A minimal client WebSocket (RFC 6455) for the browser connection."""

    def __init__(self, url, extra_headers=""):
        hostport, path = url[len("ws://"):].split("/", 1)
        host, port = hostport.split(":")
        self.sock = socket.create_connection((host, int(port)), timeout=40)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall(
            f"GET /{path} HTTP/1.1\r\nHost: {hostport}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n{extra_headers}\r\n".encode()
        )
        head = b""
        while b"\r\n\r\n" not in head:
            head += self.sock.recv(1)
        if b" 101 " not in head.split(b"\r\n")[0]:
            raise RuntimeError(f"no WebSocket upgrade: {head!r}")
        self.next_id = 0
        self.events = []

    def _recv_exact(self, n):
        data = b""
        while len(data) < n:
            chunk = self.sock.recv(n - len(data))
            if not chunk:
                raise ConnectionError("the DevTools connection closed")
            data += chunk
        return data

    def _read_message(self):
        message = b""
        while True:
            b0, b1 = self._recv_exact(2)
            n = b1 & 0x7F
            if n == 126:
                n = struct.unpack(">H", self._recv_exact(2))[0]
            elif n == 127:
                n = struct.unpack(">Q", self._recv_exact(8))[0]
            payload = self._recv_exact(n)
            opcode = b0 & 0x0F
            if opcode == 8:
                raise ConnectionError("the DevTools connection closed")
            if opcode in (0, 1, 2):
                message += payload
                if b0 & 0x80:
                    return json.loads(message)

    def send(self, method, params=None, session=None):
        self.next_id += 1
        msg = {"id": self.next_id, "method": method, "params": params or {}}
        if session:
            msg["sessionId"] = session
        data = json.dumps(msg).encode()
        mask = os.urandom(4)
        head = bytes([0x81])
        if len(data) < 126:
            head += bytes([0x80 | len(data)])
        elif len(data) < 65536:
            head += bytes([0x80 | 126]) + struct.pack(">H", len(data))
        else:
            head += bytes([0x80 | 127]) + struct.pack(">Q", len(data))
        self.sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))
        while True:
            reply = self._read_message()
            if reply.get("id") == self.next_id:
                return reply
            self.events.append(reply)

    def wait_event(self, method, match=lambda p: True, timeout=15):
        deadline = time.time() + timeout
        self.sock.settimeout(1)
        try:
            while time.time() < deadline:
                for i, e in enumerate(self.events):
                    if e.get("method") == method and match(e.get("params", {})):
                        return self.events.pop(i)
                try:
                    self.events.append(self._read_message())
                except socket.timeout:
                    pass
        finally:
            self.sock.settimeout(40)
        raise AssertionError(f"no {method} event within {timeout}s")

    def close(self):
        self.sock.close()


def strip_urls(s):
    return [t["url"] for t in s.call("tab.list")]


def main():
    routes = {
        "/a": ("text/html", "<!doctype html><title>Page A</title><p>a</p>"),
        "/b": ("text/html", "<!doctype html><title>Page B</title><p>b</p>"),
        "/opener": ("text/html", "<!doctype html><title>Opener</title><p>opener</p>"),
    }
    with PageServer(routes) as srv, Sprig(WORLD, cdp_port=PORT) as s:
        version = s.wait_for(lambda: http("/json/version"), timeout=20)
        check(version["webSocketDebuggerUrl"].endswith("/devtools/browser/sprig"), f"the port is Sprig's own, not a browser process's ({version['webSocketDebuggerUrl']})")
        listed = http("/json/list")
        check(all(not t["url"].startswith("http://sprig.localhost/chrome") for t in listed), "the chrome strip is not a target")

        # Chrome's guards: no DNS rebinding through a site's name, no WebSocket from a web page.
        check(http_status("/json/version", {"Host": "evil.test"}) == 500, "a request whose Host is a name, not an IP or localhost, is refused")
        check(http_status("/json/version", {"Host": f"localhost:{PORT}"}) == 200, "Host localhost is accepted")
        try:
            Cdp(version["webSocketDebuggerUrl"], extra_headers="Origin: https://evil.test\r\n").close()
            refused = False
        except (RuntimeError, ConnectionError):
            refused = True
        check(refused, "a WebSocket with an Origin header, as a web page sends it, is refused")

        # HTTP endpoints.
        made = http("/json/new?" + srv.url("/a"), "PUT")
        check(s.wait_for(lambda: srv.url("/a") in strip_urls(s), timeout=10), "/json/new opens a tab in the strip")
        check(any(t["id"] == made["id"] for t in http("/json/list")), "its target is in /json/list")
        check(http(f"/json/close/{made['id']}") == "Target is closing", "/json/close accepts the target")
        check(s.wait_for(lambda: srv.url("/a") not in strip_urls(s), timeout=10), "and the tab leaves the strip")

        # Browser connection, as Playwright drives it.
        cdp = Cdp(version["webSocketDebuggerUrl"])
        cdp.send("Target.setDiscoverTargets", {"discover": True})
        created = cdp.send("Target.createTarget", {"url": "about:blank"})["result"]["targetId"]
        check(s.wait_for(lambda: len(s.call("tab.list")) == 2, timeout=10), "Target.createTarget opens a tab in the strip")
        session = cdp.send("Target.attachToTarget", {"targetId": created, "flatten": True})["result"]["sessionId"]
        cdp.send("Page.enable", session=session)
        cdp.send("Page.navigate", {"url": srv.url("/b")}, session=session)
        cdp.wait_event("Page.loadEventFired")
        title = cdp.send("Runtime.evaluate", {"expression": "document.title"}, session=session)["result"]["result"]["value"]
        check(title == "Page B", "a flattened session drives the new tab's page")
        check(srv.url("/b") in strip_urls(s), "the strip shows where the tool went")
        refused = cdp.send("Target.createBrowserContext")
        check("error" in refused, "Target.createBrowserContext is refused: a context is a space's profile")

        # A page opened by a page and closed at once: Sprig may not know its tab yet.
        before = {t["targetId"] for t in cdp.send("Target.getTargets")["result"]["targetInfos"]}
        cdp.events.clear()
        cdp.send("Runtime.evaluate", {"expression": f"window.open({json.dumps(srv.url('/opener'))}); 0"}, session=session)
        opened = cdp.wait_event("Target.targetCreated", lambda p: p["targetInfo"]["type"] == "page" and p["targetInfo"]["targetId"] not in before)
        check(cdp.send("Target.closeTarget", {"targetId": opened["params"]["targetInfo"]["targetId"]})["result"]["success"], "a window.open page can be closed at once")
        check(s.wait_for(lambda: srv.url("/opener") not in strip_urls(s) and len(strip_urls(s)) == 2, timeout=10), f"its tab is gone and no other tab went with it ({strip_urls(s)})")

        cdp.send("Target.closeTarget", {"targetId": created})
        check(s.wait_for(lambda: srv.url("/b") not in strip_urls(s), timeout=10), "Target.closeTarget closes the tab")

        # A second space runs its own browser process; the port still shows one browser.
        s.call("cmd", id="settings")
        s.wait_for(lambda: s.call("eval", js="document.readyState") == "complete")
        s.call("internal", message={"cmd": "space-add", "name": "Work"})
        s.call("cmd", id="space-2")
        s.call("tab.new", url=srv.url("/a"))
        work = s.wait_for(lambda: next((t for t in http("/json/list") if t["url"] == srv.url("/a")), None), timeout=20)
        check(True, "a tab of the second space is listed with the first space's tabs")
        targets = cdp.send("Target.getTargets")["result"]["targetInfos"]
        check(any(t["targetId"] == work["id"] for t in targets), "and is a target on the browser connection")
        session = cdp.send("Target.attachToTarget", {"targetId": work["id"], "flatten": True})["result"]["sessionId"]
        loaded = lambda: cdp.send("Runtime.evaluate", {"expression": "document.readyState == 'complete' && document.title"}, session=session)["result"]["result"].get("value")
        title = s.wait_for(loaded, timeout=10)
        check(title == "Page A", f"a session reaches the page in the other space's browser process ({title!r})")
        cdp.close()
    print("test_devtools_port: all checks passed")


if __name__ == "__main__":
    main()
