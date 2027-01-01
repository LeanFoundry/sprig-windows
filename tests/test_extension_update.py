"""An extension keeps its data when Sprig updates it (world smoke-ext-update). Needs the network:
the extension comes from the Chrome Web Store. Standard library only.

    python tests/test_extension_update.py
"""
import json
import os
import shutil
import sys
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sprig_bench import BenchError, Sprig, data_dir  # noqa: E402

WORLD = "smoke-ext-update"
EXT = "lidhbccbajehjnpfjpnamoiemcnhhnki"  # Easy Cookie Editor: small, with the storage permission
OLD = "0.0.1"


def profile(*parts):
    return os.path.join(data_dir(WORLD), "profiles", "Default", *parts)


def make_installed_version_old():
    """Turns the installed extension into version OLD, in a browser profile that never saw another."""
    with open(profile("extensions.json"), encoding="utf-8") as f:
        text = f.read()
    store = json.loads(text)
    record = next(r for r in (store if isinstance(store, list) else store["records"]) if r["id"] == EXT)
    old_dir = profile("extensions", EXT, OLD)
    os.rename(record["dir"], old_dir)
    manifest_path = os.path.join(old_dir, "manifest.json")
    with open(manifest_path, encoding="utf-8") as f:
        manifest = json.load(f)
    current, manifest["version"] = manifest["version"], OLD
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f)
    record["version"], record["dir"] = OLD, old_dir
    with open(profile("extensions.json"), "w", encoding="utf-8") as f:
        json.dump(store, f)
    # The browser processes let go of the folder a moment after Sprig has closed.
    deadline = time.time() + 15
    while os.path.isdir(profile("spaces")) and time.time() < deadline:
        shutil.rmtree(profile("spaces"), ignore_errors=True)
        time.sleep(0.25)
    return current


class ExtensionUpdateTest(unittest.TestCase):
    def version(self, s):
        return next((e["version"] for e in s.call("ext.list") if e["id"] == EXT), None)

    def in_extension(self, s, js):
        """Result of the promise `js` in a fresh page of the extension."""
        tab = s.call("tab.new", url=f"chrome-extension://{EXT}/manifest.json")
        try:
            s.wait_for(lambda: s.call("eval", js="!!(window.chrome && chrome.storage && chrome.runtime.id)"), timeout=3)
            s.call("eval", js=f"window.out = null; ({js}).then(v => {{ window.out = {{ done: true, v }}; }}); 0")
            return s.wait_for(lambda: s.call("eval", js="window.out"), timeout=10).get("v")
        finally:
            s.call("tab.close", id=tab)

    def wait_running(self, s, version):
        """Waits until the browser runs `version` of the extension, which it loads on its own time."""
        def check():
            try:
                return self.in_extension(s, "Promise.resolve(chrome.runtime.getManifest().version)") == version
            except BenchError:
                return False
        s.wait_for(check, timeout=25)

    def test_an_update_keeps_the_extension_storage(self):
        with Sprig(WORLD) as s:
            s.call("ext.install", input=EXT)
            s.wait_for(lambda: self.version(s), timeout=30)
        current = make_installed_version_old()
        with Sprig(WORLD, wipe=False) as s:
            self.wait_running(s, OLD)
            self.in_extension(s, "chrome.storage.local.set({ kept: 'yes' })")
            s.call("ext.install", input=EXT)
            s.wait_for(lambda: self.version(s) == current, timeout=30)
            self.wait_running(s, current)
            self.assertEqual(self.in_extension(s, "chrome.storage.local.get('kept')"), {"kept": "yes"})
        # Sprig deletes the old version's folder when it starts.
        with Sprig(WORLD, wipe=False) as s:
            self.wait_running(s, current)
            self.assertFalse(os.path.exists(profile("extensions", EXT, OLD)))
            self.assertEqual(self.in_extension(s, "chrome.storage.local.get('kept')"), {"kept": "yes"})


if __name__ == "__main__":
    unittest.main(verbosity=2)
