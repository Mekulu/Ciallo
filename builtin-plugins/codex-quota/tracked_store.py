"""Account-local credentials and Windows DPAPI storage."""
import ctypes as c
import json
import os


class Blob(c.Structure):
    _fields_ = [("size", c.c_ulong), ("ptr", c.c_void_p)]


def protect(data, encrypt):
    crypt = c.WinDLL("crypt32", use_last_error=True)
    kernel = c.WinDLL("kernel32")
    buffer = c.create_string_buffer(data)
    source, result = Blob(len(data), c.addressof(buffer)), Blob()
    transform = crypt.CryptProtectData if encrypt else crypt.CryptUnprotectData
    if not transform(c.byref(source), None, None, None, None, 1, c.byref(result)):
        raise OSError("credential storage failed")
    try:
        return c.string_at(result.ptr, result.size)
    finally:
        kernel.LocalFree(c.c_void_p(result.ptr))


def save_credential(folder, data):
    if (folder / "disabled").exists():
        return
    temp = folder / "credential.tmp"
    temp.write_bytes(protect(json.dumps(data).encode(), True))
    os.replace(temp, folder / "credential.dat")


def load_credential(folder):
    return json.loads(protect((folder / "credential.dat").read_bytes(), False))
