"""Client for Sprig's test pipe. Standard library only.

    from sprig_bench import Sprig
    with Sprig("smoke") as s:
        s.call("tab.new", url="https://example.com/")

`Sprig(world)` starts target/<triple>/debug/sprig.exe (or `exe=`, or the SPRIG_EXE environment
variable, such as dist\\sprig.exe) with SPRIG_PROBE=<world>,
a throwaway data folder under %LOCALAPPDATA%\\Sprig (<world>) that is deleted first.
"""
import errno
import json
import os
import shutil
import subprocess
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_EXE = os.environ.get("SPRIG_EXE") or os.path.join(ROOT, "target", "x86_64-pc-windows-gnu", "debug", "sprig.exe")


def data_dir(world):
    return os.path.join(os.environ["LOCALAPPDATA"], f"Sprig ({world})")


class BenchError(RuntimeError):
    pass


class Sprig:
    def __init__(self, world, exe=DEFAULT_EXE, wipe=True, cdp_port=None, env=None, args=None):
        # Sprig's own DevTools port (cdp.rs), as a user would start it.
        self.args = list(args or []) + ([f"--remote-debugging-port={cdp_port}"] if cdp_port else [])
        self.world = world
        self.exe = exe
        self.pipe = rf"\\.\pipe\sprig-bench-{world}"
        self.wipe = wipe
        self.extra_env = env or {}
        self.proc = None

    # Wiping only ever touches this world's folder, never the real "Sprig" folder.
    def _wipe(self):
        path = data_dir(self.world)
        if os.path.isdir(path):
            shutil.rmtree(path, ignore_errors=True)

    def start(self, timeout=30):
        if self.wipe:
            self._wipe()
        env = dict(os.environ, SPRIG_PROBE=self.world, **self.extra_env)
        self.proc = subprocess.Popen([self.exe, *self.args], env=env)
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                self.call("state")
                return self
            except (OSError, BenchError):
                time.sleep(0.25)
        raise BenchError("Sprig did not answer on " + self.pipe)

    def _open_pipe(self):
        """The app serves one client at a time. Until it has let go of the last one the pipe is busy,
        which Python reports as EINVAL."""
        deadline = time.time() + 5
        while True:
            try:
                return open(self.pipe, "r+b", buffering=0)
            except OSError as e:
                if e.errno != errno.EINVAL or time.time() > deadline:
                    raise
            time.sleep(0.01)

    def call(self, verb, **args):
        request = json.dumps({"verb": verb, **args}) + "\n"
        with self._open_pipe() as f:
            f.write(request.encode())
            line = b""
            while not line.endswith(b"\n"):
                chunk = f.read(65536)
                if not chunk:
                    break
                line += chunk
        reply = json.loads(line)
        if not reply.get("ok"):
            raise BenchError(reply.get("error", "failed"))
        return reply.get("result")

    def wait_for(self, check, timeout=20, interval=0.25):
        deadline = time.time() + timeout
        last = None
        while time.time() < deadline:
            last = check()
            if last:
                return last
            time.sleep(interval)
        raise BenchError(f"condition not met within {timeout}s (last: {last!r})")

    def stop(self):
        if self.proc and self.proc.poll() is None:
            try:
                self.call("quit")
                self.proc.wait(timeout=10)
            except Exception:
                self.proc.kill()
        self.proc = None

    def __enter__(self):
        return self.start()

    def __exit__(self, *exc):
        self.stop()
