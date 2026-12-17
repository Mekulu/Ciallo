"""Small lifecycle helpers for readers run with the bundled Python."""
import ctypes
from ctypes import wintypes as w
from http.client import HTTPException
import os
import threading
import time
from urllib.error import HTTPError


class Backoff:
    def __init__(self, first, limit):
        self.first = first
        self.limit = max(first, limit)
        self.reset()

    def fail(self):
        delay = self.delay
        self.delay = min(self.limit, delay * 2)
        return delay

    def reset(self):
        self.delay = self.first


class RetrySchedule:
    """Rate-limit independent polls without making healthy sources wait."""
    def __init__(self, first, limit):
        self.first, self.limit = first, limit
        self.entries = {}

    def ready(self, key, version=None):
        entry = self.entries.get(key)
        if entry is not None and entry[2] != version:
            self.reset(key)
            return True
        return entry is None or time.monotonic() >= entry[0]

    def fail(self, key, version=None):
        entry = self.entries.get(key)
        delay = entry[1] if entry and entry[2] == version else self.first
        self.entries[key] = (time.monotonic() + delay, min(self.limit, delay * 2), version)

    def reset(self, key):
        self.entries.pop(key, None)


def transient_network(error):
    if isinstance(error, HTTPError):
        return error.code in (408, 429) or 500 <= error.code < 600
    return isinstance(error, OSError) and not isinstance(error, PermissionError)


def read_body(response, limit):
    try:
        return response.read(limit)
    except HTTPException as error:
        raise OSError("incomplete HTTP response") from error


class ProcessParent:
    """A pinned process handle keeps a reused PID from looking like the host."""
    def __init__(self, pid):
        self.pid = pid
        self.handle = None
        if pid and os.name == "nt":
            self.kernel = ctypes.WinDLL("kernel32", use_last_error=True)
            self.kernel.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
            self.kernel.OpenProcess.restype = w.HANDLE
            self.kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
            self.kernel.WaitForSingleObject.restype = w.DWORD
            self.kernel.CloseHandle.argtypes = [w.HANDLE]
            self.handle = self.kernel.OpenProcess(0x00100000, False, pid)

    def running(self):
        if not self.pid:
            return True
        if os.name == "nt":
            return bool(self.handle) and self.kernel.WaitForSingleObject(self.handle, 0) == 258
        try:
            os.kill(self.pid, 0)
            return True
        except ProcessLookupError:
            return False
        except PermissionError:
            return True

    def close(self):
        if self.handle:
            self.kernel.CloseHandle(self.handle)
            self.handle = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def watch_parent(pid, on_exit):
    """Used by the separately spawned account authorization CLI."""
    parent = ProcessParent(pid)
    if not pid:
        return

    def watch():
        with parent:
            if os.name == "nt" and parent.handle:
                parent.kernel.WaitForSingleObject(parent.handle, 0xffffffff)
            else:
                delay = threading.Event()
                while parent.running():
                    delay.wait(.5)
            on_exit()

    threading.Thread(target=watch, name="reader parent", daemon=True).start()


class BasicLimits(ctypes.Structure):
    _fields_ = [("process_time", ctypes.c_int64), ("job_time", ctypes.c_int64),
                ("flags", w.DWORD), ("min_working_set", ctypes.c_size_t),
                ("max_working_set", ctypes.c_size_t), ("active_limit", w.DWORD),
                ("affinity", ctypes.c_size_t), ("priority", w.DWORD), ("schedule", w.DWORD)]


class ExtendedLimits(ctypes.Structure):
    _fields_ = [("basic", BasicLimits), ("io_counters", ctypes.c_uint64 * 6),
                ("process_memory", ctypes.c_size_t), ("job_memory", ctypes.c_size_t),
                ("peak_process", ctypes.c_size_t), ("peak_job", ctypes.c_size_t)]


_process_job = None


def own_process_tree():
    """Join a kill-on-close job before launching readers so all children inherit it."""
    global _process_job
    if os.name != "nt" or _process_job is not None:
        return
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateJobObjectW.argtypes = [ctypes.c_void_p, w.LPCWSTR]
    kernel.CreateJobObjectW.restype = w.HANDLE
    kernel.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]
    kernel.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
    kernel.GetCurrentProcess.restype = w.HANDLE
    kernel.CloseHandle.argtypes = [w.HANDLE]
    job = kernel.CreateJobObjectW(None, None)
    if not job:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        info = ExtendedLimits()
        info.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not kernel.SetInformationJobObject(job, 9, ctypes.byref(info), ctypes.sizeof(info)):
            raise ctypes.WinError(ctypes.get_last_error())
        if not kernel.AssignProcessToJobObject(job, kernel.GetCurrentProcess()):
            raise ctypes.WinError(ctypes.get_last_error())
    except BaseException:
        kernel.CloseHandle(job)
        raise
    # The worker itself is a member. Windows closes this handle at process exit.
    _process_job = job
