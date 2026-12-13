"""Spell check in the real app.

    python tests/test_spellcheck.py [shot.png]

A fresh data folder has spell check off, including fields that ask for it. Turning it on in
Settings > General reaches open pages at once, without a reload, and turning it off again puts
them back. The default search engine is Google.
"""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig
from page_fixtures import PageServer, WORLD, check, open_page, page, settle

FORM = """<!doctype html><html><head><meta charset="utf-8"><title>Form</title>
<style>body{font:20px sans-serif;margin:24px} textarea{width:520px;height:80px;font:20px sans-serif}</style></head>
<body><textarea id="plain">ok, Mohon persetujuan lebih lanjut</textarea>
<textarea id="asks" spellcheck="true">teh qiuck brwon fox</textarea>
<div id="edit" contenteditable="true">helo wrold</div></body></html>"""

STATE = "JSON.stringify(['plain','asks','edit'].map(id => document.getElementById(id).spellcheck))"
SWITCH = "document.querySelector('button[aria-label=\"Check spelling\"]')"


def fields(s):
    # A field that asks for checking is only overridden once it is focused, the way a user meets it.
    page(s, "document.getElementById('asks').focus(); document.getElementById('plain').focus(); true")
    return page(s, STATE)


def toggle(s, settings, back):
    s.call("tab.activate", id=settings)
    s.wait_for(lambda: page(s, SWITCH + " !== null"), timeout=10)
    page(s, SWITCH + ".click(); true")
    settle(0.6)
    s.call("tab.activate", id=back)
    settle(0.3)


def main():
    shot = sys.argv[1] if len(sys.argv) > 1 else None
    with PageServer({"/form": ("text/html", FORM)}) as srv, Sprig(WORLD) as s:
        form = open_page(s, srv.url("/form"))
        check(fields(s) == "[false,false,false]", f"off by default, also where a field asks for it ({fields(s)})")
        if shot:
            s.call("shot", path=shot)

        settings = s.call("tab.new", url="sprig://settings#general")
        s.call("tab.activate", id=settings)
        s.wait_for(lambda: page(s, SWITCH + " !== null"), timeout=10)
        check(page(s, SWITCH + ".getAttribute('aria-checked')") == "false", "the switch starts off")
        engine = page(s, "document.querySelector('.preset-line select').selectedOptions[0].textContent")
        check(engine == "Google", f"Google is the default search engine ({engine})")

        toggle(s, settings, form)
        check(page(s, STATE) == "[true,true,true]", f"turning it on reaches the open page ({page(s, STATE)})")

        toggle(s, settings, form)
        check(fields(s) == "[false,false,false]", f"turning it off again ({fields(s)})")
    print("test_spellcheck: all checks passed")


if __name__ == "__main__":
    main()
