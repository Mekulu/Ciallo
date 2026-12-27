"""Manual Windows Shell integration. Use a fresh temp tree containing only test-owned files.
Usage: python tests/explorer_transfer_smoke.py <absolute path to Ciallo test binary>
"""
import ctypes as ct
from ctypes import wintypes as wt
from pathlib import Path
import subprocess
import sys
import tempfile
import time


class FileOp(ct.Structure):
    _fields_ = [
        ("hwnd", wt.HWND), ("func", wt.UINT), ("src", wt.LPCWSTR), ("dst", wt.LPCWSTR),
        ("flags", wt.WORD), ("aborted", wt.BOOL), ("mappings", wt.LPVOID), ("caption", wt.LPCWSTR)
    ]


def run(binary):
    # Copy, move, delete a known list of files, never a wildcard or an existing directory.
    shell_op = ct.WinDLL("shell32").SHFileOperationW
    shell_op.argtypes = [ct.POINTER(FileOp)]
    shell_op.restype = ct.c_int
    with tempfile.TemporaryDirectory(prefix="ciallo-transfer-fixture-") as directory:
        root = Path(directory).resolve()
        src, copy, moved = [root / name for name in ("original", "copied", "moved")]
        for folder in (src, copy, moved):
            folder.mkdir()
        # A few hundred files are enough to surface the shell's progress dialog on a busy PC.
        count = int(sys.argv[2]) if len(sys.argv) > 2 else 480
        assert 1 <= count <= 3000
        files = ["Ciallo-test-%05d.txt" % i for i in range(count)]
        for name in files:
            (src / name).write_bytes(b"Ciallo test")
        log = (root / "observer.log").open("wb")
        child = subprocess.Popen([str(binary), "--ignored", "--nocapture", "--exact",
                                 "transfers::shell::tests::observe_shell_fixture"],
                                 cwd=root, creationflags=subprocess.CREATE_NO_WINDOW,
                                 stdout=log, stderr=subprocess.STDOUT)
        try:
            time.sleep(1)
            assert child.poll() is None
            for op, source, dest in [(2, src, copy), (1, copy, moved), (3, moved, None)]:
                assert source.resolve().parent == root and not source.is_junction()
                assert not dest or (dest.resolve().parent == root and not dest.is_junction())
                paths = [source / name for name in files]
                assert all(p.is_file() and not p.is_symlink() and p.stat().st_size == 11 for p in paths)
                strings = ct.create_unicode_buffer("\0".join(map(str, paths)) + "\0")
                target = ct.create_unicode_buffer(str(dest) + "\0") if dest else None
                task = FileOp(None, op, ct.cast(strings, wt.LPCWSTR),
                              ct.cast(target, wt.LPCWSTR) if target else None, 0x410, False, None, None)
                start = time.monotonic()
                rc = shell_op(ct.byref(task))
                print("Shell operation", op, "returned", rc, "elapsed", round(time.monotonic()-start, 2), flush=True)
                assert rc == 0 and not task.aborted
                if dest:
                    assert len(list(dest.iterdir())) == len(files)
                if op in (1, 3):
                    assert not list(source.iterdir())
                time.sleep(1)
        finally:
            (root / "fixture-done").touch()
            child.wait(timeout=12)
            log.close()
            print((root / "observer.log").read_text(encoding="utf8", errors="replace"))
        assert child.returncode == 0


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(strict=True))
