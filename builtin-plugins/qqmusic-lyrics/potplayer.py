"""Read local audio and minimized video through PotPlayer InternalSimpleCmd."""
import ctypes as C
from ctypes import wintypes as W
from pathlib import Path
import time

u = C.WinDLL('user32', use_last_error=True)
def api(name, result, *args):
    proc = getattr(u, name)
    proc.restype, proc.argtypes = result, args
    return proc

ptr = C.c_ssize_t
wndproc = C.WINFUNCTYPE(ptr, W.HWND, W.UINT, W.WPARAM, W.LPARAM)
enumproc = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
enumerate_windows = api('EnumWindows', W.BOOL, enumproc, W.LPARAM)
window_class = api('GetClassNameW', C.c_int, W.HWND, W.LPWSTR, C.c_int)
foreground = api('GetForegroundWindow', W.HWND)
AUDIO = {'.wav', '.mp3', '.flac', '.m4a', '.aac', '.ogg'}
iconic = api('IsIconic', W.BOOL, W.HWND)
send = api('SendMessageTimeoutW', ptr, W.HWND, W.UINT, W.WPARAM, W.LPARAM, W.UINT, W.UINT, C.POINTER(C.c_size_t))
create = api('CreateWindowExW', W.HWND, W.DWORD, W.LPCWSTR, W.LPCWSTR, W.DWORD,
             C.c_int, C.c_int, C.c_int, C.c_int, W.HWND, W.HMENU, W.HINSTANCE, W.LPVOID)
subclass = api('SetWindowLongPtrW' if C.sizeof(ptr) == 8 else 'SetWindowLongW', ptr, W.HWND, C.c_int, ptr)
forward = api('CallWindowProcW', ptr, ptr, W.HWND, W.UINT, W.WPARAM, W.LPARAM)

class CopyData(C.Structure):
    _fields_ = [('command', C.c_size_t), ('size', W.DWORD), ('data', C.c_void_p)]

class PotPlayer:
    def __init__(self):
        self.hwnd = None
        self.path = ''
        self.selected = None

    def receive(self, hwnd, msg, wparam, lparam):
        if msg == 0x4a and lparam:
            payload = CopyData.from_address(lparam)
            if payload.command == 0x6020 and payload.data and 0 < payload.size <= 131072:
                self.path = C.string_at(payload.data, payload.size).rstrip(b'\0').decode('utf-8', errors='replace')
                return 1
        return forward(self.original, hwnd, msg, wparam, lparam)

    def read(self):
        windows = []
        @enumproc
        def collect(window, _):
            name = C.create_unicode_buffer(256)
            window_class(window, name, len(name))
            if name.value in ('PotPlayer64', 'PotPlayer'):
                windows.append(window)
            return True
        enumerate_windows(collect, 0)
        candidates = [(window, self.read_window(window)) for window in windows]
        candidates = [(window, sample) for window, sample in candidates if sample]
        if not candidates:
            self.selected = None
            return None
        front = foreground()
        window, sample = max(candidates, key=lambda item: (item[1]['playing'], item[0] == front, item[0] == self.selected))
        self.selected = window
        return sample

    def read_window(self, window):
        def query(command, argument=0):
            value = C.c_size_t()
            if send(window, 0x400, command, argument, 2, 100, C.byref(value)):
                return value.value
            return None
        state = query(0x5006)
        if state not in (1, 2):
            return None
        if not self.hwnd:
            self.callback = wndproc(self.receive)
            self.hwnd = create(0, 'STATIC', '', 0, 0, 0, 0, 0, -3, None, None, None)
            if not self.hwnd:
                return None
            self.original = subclass(self.hwnd, -4, C.cast(self.callback, C.c_void_p).value)
        self.path = ''
        query(0x6020, self.hwnd)
        file = Path(self.path)
        if not file.is_absolute() or not file.is_file():
            return None
        if file.suffix.lower() not in AUDIO and not iconic(window):
            return None
        position, duration = query(0x5004), query(0x5002)
        if position is None or duration is None:
            return None
        return {'player':'local','source':'PotPlayer','title':file.stem,'mediaPath':str(file),
                'playing':state == 2,'positionMs':position,'durationMs':duration,
                'playbackRate':(query(0x5015) or 1000) / 1000, 'lastUpdatedMs':int(time.time()*1000)}
