"""Import from other browsers, end to end in the real app (world: smoke-import).

Builds a fixture Chrome, Edge and Opera data folder in a temp dir, points the app at it
(SPRIG_IMPORT_ROOT for the settings page, `root` for the bench verbs), imports through the
settings page and through `import.run`, then checks the address suggestions.

    python tests/test_import.py [screenshot.png]
"""
import json
import os
import shutil
import sqlite3
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import Sprig, BenchError  # noqa: E402

WORLD = "smoke-import"
EPOCH_GAP = 11_644_473_600


def chromium(unix):
    return (unix + EPOCH_GAP) * 1_000_000


def url_node(name, url, added=0):
    return {"type": "url", "name": name, "url": url, "date_added": str(chromium(added) if added else 0)}


def folder(name, *children):
    return {"type": "folder", "name": name, "children": list(children)}


def write_bookmarks(path, bar, other=()):
    doc = {
        "roots": {
            "bookmark_bar": folder("Bookmarks bar", *bar),
            "other": folder("Other bookmarks", *other),
            "synced": folder("Mobile bookmarks"),
        },
        "version": 1,
    }
    with open(path, "w", encoding="utf-8") as f:
        json.dump(doc, f)


def write_history(path, rows):
    db = sqlite3.connect(path)
    db.execute(
        "create table urls(id integer primary key, url longvarchar, title longvarchar, visit_count integer default 0 not null,"
        " typed_count integer default 0 not null, last_visit_time integer not null, hidden integer default 0 not null)"
    )
    for url, title, visits, when, hidden in rows:
        db.execute(
            "insert into urls(url, title, visit_count, last_visit_time, hidden) values(?,?,?,?,?)",
            (url, title, visits, chromium(when), hidden),
        )
    db.commit()
    db.close()


def build_fixture(root):
    chrome = os.path.join(root, "Google", "Chrome", "User Data")
    os.makedirs(os.path.join(chrome, "Default"))
    os.makedirs(os.path.join(chrome, "Profile 1"))
    with open(os.path.join(chrome, "Local State"), "w") as f:
        json.dump({"profile": {"info_cache": {"Profile 1": {"name": "Work"}}}}, f)
    write_bookmarks(
        os.path.join(chrome, "Default", "Bookmarks"),
        [
            url_node("Rustacean Guide", "https://rustacean.test/guide", 1_700_000_000),
            folder("Dev", url_node("Crate Index", "https://cratedex.test/", 1_700_000_100), folder("Deep", url_node("Deep Nugget", "https://nugget.test/deep"))),
            url_node("Bookmarklet", "javascript:alert(1)"),
        ],
        [url_node("Settings", "chrome://settings")],
    )
    write_history(
        os.path.join(chrome, "Default", "History"),
        [
            ("https://zebra-history.test/page", "Zebra history page", 7, 1_720_000_000, 0),
            ("https://rustacean.test/guide", "Rustacean Guide", 3, 1_720_000_100, 0),
            ("https://older.test/", "Older page", 1, 1_600_000_000, 0),
            ("chrome://version/", "About Chrome", 9, 1_720_000_000, 0),
            ("https://hidden.test/", "Hidden frame", 2, 1_720_000_000, 1),
        ],
    )
    # A second profile: one new bookmark and one already in the first.
    write_bookmarks(
        os.path.join(chrome, "Profile 1", "Bookmarks"),
        [url_node("Rustacean Guide again", "https://rustacean.test/guide"), url_node("Work Wiki", "https://wiki-work.test/")],
    )
    edge = os.path.join(root, "Microsoft", "Edge", "User Data", "Default")
    os.makedirs(edge)
    write_history(os.path.join(edge, "History"), [("https://edgeonly.test/news", "Edge only news", 2, 1_721_000_000, 0)])


def kinds(items, needle):
    return [(i["kind"], i["url"]) for i in items if needle in i["url"] and i["kind"] in ("bookmark", "history")]


def page_eval(s, js):
    return s.call("eval", js=js)


SETTINGS_ROWS = (
    "JSON.stringify([...document.querySelectorAll('#pane .row')].map(r => ({"
    "label: (r.querySelector('.label') || {}).textContent || '',"
    "desc: (r.querySelector('.desc') || {}).textContent || '',"
    "buttons: [...r.querySelectorAll('button')].map(b => b.textContent + (b.disabled ? '!' : ''))})))"
)


def settings_rows(s):
    raw = page_eval(s, SETTINGS_ROWS)
    return json.loads(raw) if isinstance(raw, str) else raw


def click_import(s, label):
    js = (
        "(() => { const row = [...document.querySelectorAll('#pane .row')].find(r => (r.querySelector('.label') || {}).textContent === %s);"
        " const b = row && [...row.querySelectorAll('button')].find(x => x.textContent === 'Import'); if (!b) return false; b.click(); return true; })()"
    ) % json.dumps(label)
    assert page_eval(s, js) is True, f"no Import button on the {label} row"


def main():
    shot = sys.argv[1] if len(sys.argv) > 1 else None
    root = tempfile.mkdtemp(prefix="sprig-import-fixture-")
    try:
        build_fixture(root)
        s = Sprig(WORLD, env={"SPRIG_IMPORT_ROOT": root})
        s.start()
        try:
            run(s, root, shot)
        finally:
            s.stop()
        # Imported data survives a restart (nothing is wiped this time).
        s2 = Sprig(WORLD, wipe=False, env={"SPRIG_IMPORT_ROOT": root})
        s2.start()
        try:
            items = s2.call("suggest", q="rustacean")
            assert ("bookmark", "https://rustacean.test/guide") in kinds(items, "rustacean"), items
            assert kinds(s2.call("suggest", q="zebra"), "zebra") == [("history", "https://zebra-history.test/page")]
            print("persisted across restart: ok")
        finally:
            s2.stop()
    finally:
        shutil.rmtree(root, ignore_errors=True)
    print("test_import: all checks passed")


def run(s, root, shot):
    assert s.call("suggest", q="rustacean") == [] or all(i["kind"] in ("search", "site", "url") for i in s.call("suggest", q="rustacean"))

    # Detection with counts.
    scan = s.call("import.scan", root=root)
    found = {x["id"]: x for x in scan["sources"]}
    assert list(found) == ["chrome:Default", "chrome:Profile 1", "edge:Default"], list(found)
    assert found["chrome:Default"]["label"] == "Google Chrome"
    assert found["chrome:Profile 1"]["label"] == "Google Chrome (Work)"
    assert (found["chrome:Default"]["bookmarks"], found["chrome:Default"]["history"]) == (3, 3), found["chrome:Default"]
    assert (found["chrome:Profile 1"]["bookmarks"], found["chrome:Profile 1"]["history"]) == (2, 0)
    assert (found["edge:Default"]["bookmarks"], found["edge:Default"]["history"]) == (0, 1)
    print("scan: ok", [(k, v["bookmarks"], v["history"]) for k, v in found.items()])

    # The settings page lists them and imports on click.
    s.call("tab.new", url="sprig://settings#browsing")
    rows = s.wait_for(lambda: (lambda r: r if any(x["label"] == "Microsoft Edge" for x in r) else None)(settings_rows(s)), timeout=20)
    by_label = {x["label"]: x for x in rows}
    assert by_label["Google Chrome"]["desc"] == "3 bookmarks, 3 history entries", by_label["Google Chrome"]
    assert by_label["Google Chrome (Work)"]["desc"] == "2 bookmarks, 0 history entries"
    assert by_label["Microsoft Edge"]["desc"] == "0 bookmarks, 1 history entry"
    assert "Import" in by_label["Google Chrome"]["buttons"] and "Import all" in by_label["Import from another browser"]["buttons"]
    print("settings block: ok")
    if shot:
        s.call("resize", width=1280, height=820)
        s.call("eval", js="document.querySelector('#pane h3') && document.querySelector('#pane h3').scrollIntoView({block:'start'})")

    click_import(s, "Google Chrome")
    rows = s.wait_for(lambda: (lambda r: r if any(x["label"].startswith("Imported") for x in r) else None)(settings_rows(s)), timeout=20)
    result = [x for x in rows if x["label"].startswith("Imported")][0]
    assert result["label"] == "Imported 3 bookmarks and 3 history entries", result
    print("UI import:", result["label"])
    if shot:
        s.call("shot", path=shot)

    # Suggestions the address field would list.
    items = s.call("suggest", q="rustacean")
    assert kinds(items, "rustacean") == [("bookmark", "https://rustacean.test/guide")], items  # bookmark wins over the same history page
    assert kinds(s.call("suggest", q="nugget"), "nugget") == [("bookmark", "https://nugget.test/deep")]
    assert kinds(s.call("suggest", q="zebra"), "zebra") == [("history", "https://zebra-history.test/page")]
    assert kinds(s.call("suggest", q="older"), "older") == [("history", "https://older.test/")]
    for hidden in ("hidden", "bookmarklet", "version", "settings"):
        assert not [i for i in s.call("suggest", q=hidden) if i["kind"] in ("bookmark", "history")], hidden
    print("suggestions: ok")

    # The same list in the real address field.
    s.call("tab.activate", id=s.call("tab.list")[0]["id"])
    s.call("eval", target="chrome", js="(() => { const i = document.getElementById('addr'); i.focus(); i.value = 'zebra'; i.dispatchEvent(new Event('input', {bubbles: true})); return true; })()")
    rows_js = "JSON.stringify([...document.querySelectorAll('.suggest .sg')].map(r => r.textContent))"

    def shown():
        raw = s.call("eval", target="chrome", js=rows_js)
        got = json.loads(raw) if isinstance(raw, str) else raw
        return got if any("zebra-history.test" in g for g in got) else None

    print("address field rows:", s.wait_for(shown, timeout=10))
    s.call("eval", target="chrome", js="document.getElementById('addr').blur()")

    # Importing the same profile again changes nothing; the rest of the browsers add only what is new.
    again = s.call("import.run", root=root, id="chrome:Default")
    assert (again["bookmarks"], again["history"], again["message"]) == (0, 0, "Nothing new to import"), again
    everything = s.call("import.run", root=root)
    assert (everything["bookmarks"], everything["history"]) == (1, 1), everything  # Work Wiki, Edge news
    assert everything["message"] == "Imported 1 bookmark and 1 history entry", everything
    assert kinds(s.call("suggest", q="edge only"), "edgeonly") == [("history", "https://edgeonly.test/news")]
    result = s.call("import.run", root=os.path.join(root, "missing"), id="chrome:Default")
    assert result["errors"] and result["message"] == "Nothing new to import", result
    print("dedupe and merge: ok")


if __name__ == "__main__":
    main()
