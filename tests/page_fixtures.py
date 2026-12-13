"""Shared helpers for the page-tool tests (reader, dusk, curtain). Standard library only.

    with PageServer(routes) as srv:
        url = srv.url("/article")            # http://127.0.0.1:<port>/article
        other = srv.url("/article", host="localhost")   # a different host, same server

`routes` maps a path to (content_type, body_bytes_or_str).
"""
import http.server
import json
import os
import struct
import threading
import time
import zlib

WORLD = "smoke-pages"


class PageServer:
    def __init__(self, routes):
        self.routes = {k: (ct, body.encode() if isinstance(body, str) else body) for k, (ct, body) in routes.items()}
        outer = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                path = self.path.split("?")[0]
                hit = outer.routes.get(path)
                if not hit:
                    self.send_error(404)
                    return
                self.send_response(200)
                self.send_header("Content-Type", hit[0])
                self.send_header("Content-Length", str(len(hit[1])))
                self.end_headers()
                self.wfile.write(hit[1])

            def log_message(self, *args):
                pass

        self.httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = self.httpd.server_address[1]
        self.thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)

    def url(self, path, host="127.0.0.1"):
        return f"http://{host}:{self.port}{path}"

    def __enter__(self):
        self.thread.start()
        return self

    def __exit__(self, *exc):
        self.httpd.shutdown()
        self.httpd.server_close()


def png_bytes(width, height, rgb):
    """A flat-colour PNG."""
    row = b"\x00" + bytes(rgb) * width
    raw = row * height

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


class Png:
    """Decoded 8-bit PNG (greyscale, RGB or RGBA, not interlaced), enough to sample screenshot pixels."""

    def __init__(self, path):
        data = open(path, "rb").read()
        assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
        pos, idat = 8, b""
        while pos < len(data):
            (length,) = struct.unpack(">I", data[pos:pos + 4])
            kind = data[pos + 4:pos + 8]
            body = data[pos + 8:pos + 8 + length]
            if kind == b"IHDR":
                self.width, self.height, depth, ctype, _, _, interlace = struct.unpack(">IIBBBBB", body)
                assert depth == 8 and interlace == 0, "unsupported PNG"
                self.channels = {0: 1, 2: 3, 4: 2, 6: 4}[ctype]
            elif kind == b"IDAT":
                idat += body
            pos += 12 + length
        raw = zlib.decompress(idat)
        stride, bpp = self.width * self.channels, self.channels
        rows, prev = [], bytearray(stride)
        i = 0
        for _ in range(self.height):
            ft = raw[i]
            line = bytearray(raw[i + 1:i + 1 + stride])
            i += 1 + stride
            for x in range(stride):
                a = line[x - bpp] if x >= bpp else 0
                b = prev[x]
                c = prev[x - bpp] if x >= bpp else 0
                if ft == 1:
                    line[x] = (line[x] + a) & 255
                elif ft == 2:
                    line[x] = (line[x] + b) & 255
                elif ft == 3:
                    line[x] = (line[x] + (a + b) // 2) & 255
                elif ft == 4:
                    p = a + b - c
                    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                    pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                    line[x] = (line[x] + pred) & 255
            rows.append(line)
            prev = line
        self.rows = rows

    def at(self, x, y):
        row = self.rows[y]
        if self.channels >= 3:
            return tuple(row[x * self.channels:x * self.channels + 3])
        return (row[x * self.channels],) * 3


def luma(rgb):
    return (0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]) / 255


def wait_loaded(s, url_part, timeout=20):
    """Waits until the active tab shows `url_part` and has finished loading."""
    def check():
        for tab in s.call("tab.list"):
            if tab["active"] and url_part in tab["url"] and not tab["loading"]:
                return tab
        return None
    tab = s.wait_for(check, timeout=timeout)
    # The tab's loading flag can flip before the document is complete.
    s.wait_for(lambda: s.call("eval", js="document.readyState") == "complete", timeout=timeout)
    return tab


def open_page(s, url):
    tab_id = s.call("tab.new", url=url)
    s.call("tab.activate", id=tab_id)
    wait_loaded(s, url.split("://", 1)[1].split("/", 1)[0])
    return tab_id


def page(s, js):
    return s.call("eval", js=js)


def data_file(s, name):
    """A JSON file of the default profile, or None when it is not there yet."""
    path = os.path.join(os.environ["LOCALAPPDATA"], f"Sprig ({s.world})", "profiles", "Default", name)
    return json.load(open(path, encoding="utf-8")) if os.path.exists(path) else None


def settle(seconds=0.4):
    time.sleep(seconds)


def check(cond, message):
    if not cond:
        raise AssertionError(message)
    print("ok  ", message)
