"""Local HTML files through executable arguments and the address resolver.

    python tests/test_local_files.py

SPRIG_EXE selects the executable. Each run uses fresh SPRIG_PROBE worlds and
local fixtures; unresolved inputs fall back to about:blank instead of a search site.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import uuid

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import BenchError, Sprig, data_dir
from page_fixtures import check


KINDS = ("backslash", "forward-slash", "file-url")
SNAPSHOT = """JSON.stringify([
    document.readyState,
    location.protocol,
    document.title,
    document.getElementById('fixture')?.textContent,
    location.hash,
    location.search
])"""


def fixture(root, phase, kind):
    marker = f"{phase} {kind} local document"
    path = root / f"{phase} {kind} space # hash %25 café 日本語.html"
    path.write_text(
        f"<!doctype html><meta charset='utf-8'><title>{marker}</title>"
        f"<p id='fixture'>{marker}</p>",
        encoding="utf-8",
    )
    if kind == "backslash":
        address = str(path)
    elif kind == "forward-slash":
        address = path.as_posix()
    else:
        address = path.as_uri()
    return address, marker


def prepare(world):
    # Seed only this throwaway profile. A regression must not issue a web search.
    profile = Path(data_dir(world)) / "profiles" / "Default"
    profile.mkdir(parents=True)
    (profile / "settings.json").write_text(
        json.dumps({"search_url": "about:blank#unresolved-%s", "restore_session": False}),
        encoding="utf-8",
    )
    return Sprig(world, wipe=False)


def environment(s):
    return dict(os.environ, SPRIG_PROBE=s.world)


def start(s, *addresses):
    # Keep arguments separate so subprocess exercises Windows quoting as a shell launch does.
    s.proc = subprocess.Popen([s.exe, *addresses], env=environment(s))

    def ready():
        if s.proc.poll() is not None:
            raise AssertionError(f"Sprig exited before answering: {s.proc.returncode}")
        try:
            s.call("state")
            return True
        except (OSError, BenchError):
            return False

    s.wait_for(ready, timeout=30)


def loaded(s, marker):
    expected = ["complete", "file:", marker, marker, "", ""]
    last = None

    def matches():
        nonlocal last
        try:
            last = json.loads(s.call("eval", js=SNAPSHOT))
        except BenchError:
            return False
        return last == expected

    try:
        s.wait_for(matches, timeout=20)
    except BenchError as error:
        raise AssertionError(f"{marker}: expected {expected!r}, last document {last!r}") from error
    check(last == expected, f"{marker}: file protocol, title and document content loaded")


def stop(s):
    proc = s.proc
    try:
        s.stop()
        if proc is not None:
            proc.wait(timeout=10)
    finally:
        shutil.rmtree(data_dir(s.world), ignore_errors=True)


def main():
    if os.name != "nt":
        raise SystemExit("test_local_files requires Windows")
    world = "smoke-files-" + uuid.uuid4().hex[:8]
    with tempfile.TemporaryDirectory(prefix="sprig-local-files-") as directory:
        root = Path(directory).resolve()
        for index, kind in enumerate(KINDS):
            address, marker = fixture(root, "cold", kind)
            s = prepare(f"{world}-cold-{index}")
            try:
                start(s, address)
                loaded(s, marker)
            finally:
                stop(s)

        s = prepare(world + "-forward")
        try:
            start(s)
            for kind in KINDS:
                address, marker = fixture(root, "forwarded", kind)
                before = len(s.call("tab.list"))
                result = subprocess.run([s.exe, address], env=environment(s), timeout=10)
                check(result.returncode == 0, f"{kind}: forwarding process exits successfully")
                check(s.proc.poll() is None, f"{kind}: original isolated process stays alive")
                s.wait_for(lambda: len(s.call("tab.list")) == before + 1, timeout=15)
                loaded(s, marker)

            # Bench nav calls navigate_active, the same resolver as the address field.
            for kind in KINDS:
                address, marker = fixture(root, "address", kind)
                s.call("nav", url=address)
                loaded(s, marker)
        finally:
            stop(s)
    print("test_local_files: all checks passed")


if __name__ == "__main__":
    main()
