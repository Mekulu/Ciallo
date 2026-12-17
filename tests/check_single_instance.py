"""Run on Windows with a local-layout Ciallo binary. Never signal a user's instance."""
import ctypes
from ctypes import wintypes as w
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


kernel = ctypes.WinDLL("kernel32", use_last_error=True)
kernel.CreateEventW.argtypes = (w.LPVOID, w.BOOL, w.BOOL, w.LPCWSTR)
kernel.CreateEventW.restype = w.HANDLE
kernel.WaitForSingleObject.argtypes = (w.HANDLE, w.DWORD)
kernel.CloseHandle.argtypes = (w.HANDLE,)
EVENT = r"Local\Ciallo.Desktop.OpenTodo.7B06BF01"


def check(source):
    event = kernel.CreateEventW(None, False, False, EVENT)
    err = ctypes.get_last_error()
    if not event:
        raise ctypes.WinError(err)
    try:
        if err == 183:
            raise RuntimeError("Close the running single-instance build before this test")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            exe = root / "Ciallo.exe"
            shutil.copyfile(source, exe)
            for dll in ("msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"):
                shutil.copyfile(source.parent / dll, root / dll)
            env = dict(os.environ, LOCALAPPDATA=tmp, APPDATA=tmp, USERPROFILE=tmp, HOME=tmp,
                       CODEX_HOME=str(root / "empty-codex"))
            env.pop("WAKUWAKU_NATIVE_PORT", None)
            for args in ([], ["--open-todo"], ["--unknown"]):
                with subprocess.Popen([exe, *args], cwd=root, env=env,
                                      creationflags=subprocess.CREATE_NO_WINDOW) as child:
                    try:
                        deadline = time.monotonic() + 5
                        while child.poll() is None and time.monotonic() < deadline:
                            if (root / "native-data").exists():
                                raise AssertionError(f"duplicate {args} initialized a second profile")
                            time.sleep(0.005)
                        assert child.poll() == 0, f"duplicate {args} did not exit cleanly"
                    finally:
                        if child.poll() is None:
                            child.kill()
                assert not (root / "native-data").exists()
                assert kernel.WaitForSingleObject(event, 0) == (0 if args == ["--open-todo"] else 258)
            print("PASS: duplicate launches exit before profile creation; only --open-todo signals the owner")
            # Agy returns a response even with empty stdin. No hook data is sent.
            response = subprocess.run(
                [exe, "--native-agent-hook", "agy", "65535", "Stop"], cwd=root, env=env,
                input=b"", capture_output=True, check=True, timeout=8, creationflags=subprocess.CREATE_NO_WINDOW,
            )
            assert response.stdout == b'{"decision":"allow"}', response
            assert not (root / "native-data").exists()
            print("PASS: an Agent hook can still run while the desktop instance owns the event")
    finally:
        kernel.CloseHandle(event)


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve(strict=True))
