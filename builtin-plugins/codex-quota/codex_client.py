"""Read Codex limits from its existing OAuth login, then the local app server.

The discovery and request lifecycle reuse the read-only adapter previously
examined in bailong-desktop-pet/app/quota.py. No inference turn is started.
"""
from __future__ import annotations

import json
import hashlib
from http.client import HTTPException
import ctypes
import base64
import math
import msvcrt
import os
from pathlib import Path
import shutil
import subprocess
import threading
import time
from contextlib import contextmanager
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen
from reader_runtime import Backoff

_oauth_retry = (None, 0.0)
_oauth_backoff = Backoff(60, 300)


class QuotaError(RuntimeError):
    def __init__(self, code: str, account=None, identity=None):
        super().__init__(code)
        self.code = code
        self.account = account
        self.identity = identity


def find_codex() -> str:
    override = os.environ.get("CODEX_QUOTA_EXE", "").strip().strip('"')
    if override:
        if Path(override).is_file():
            return override
        raise QuotaError("not_found")
    located = shutil.which("codex.exe")
    if located:
        return located
    root = Path(os.environ.get("LOCALAPPDATA", "")) / "OpenAI/Codex/bin"
    candidates = list(root.glob("*/codex.exe"))
    if (root / "codex.exe").is_file():
        candidates.append(root / "codex.exe")
    if candidates := [p for p in candidates if p.is_file()]:
        return str(max(candidates, key=lambda p: p.stat().st_mtime_ns))
    # A global npm install normally puts only codex.cmd on PATH. Run the native
    # binary directly so neither login messages nor parameters go through cmd.
    shim = shutil.which("codex.cmd")
    npm_roots = [Path(shim).parent] if shim else []
    if os.environ.get("APPDATA"):
        npm_roots.append(Path(os.environ["APPDATA"]) / "npm")
    for npm in npm_roots:
        package = npm / "node_modules/@openai/codex"
        for root in (package / "node_modules/@openai/codex-win32-x64",
                     package.parent / "codex-win32-x64", package):
            exe = root / "vendor/x86_64-pc-windows-msvc/codex/codex.exe"
            if exe.is_file():
                return str(exe)
    raise QuotaError("not_found")


def number(value):
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    return value if math.isfinite(value) else None


def window_name(minutes, key):
    if minutes == 10080:
        return "每周"
    if minutes and minutes > 0:
        if minutes % 60 == 0:
            return f"{minutes / 60:g}小时"
        return f"{minutes:g}分钟"
    return "短期" if key == "primary" else "长期"


def parse_windows(data: dict) -> list[dict]:
    buckets = data.get("rateLimitsByLimitId")
    bucket = buckets.get("codex") if isinstance(buckets, dict) else None
    # An empty named bucket can accompany a usable default snapshot.
    for candidate in (bucket, data.get("rateLimits")):
        if isinstance(candidate, dict):
            windows = _bucket_windows(candidate)
            if any(w["remaining"] is not None for w in windows):
                return windows
    raise QuotaError("unavailable")


def _bucket_windows(bucket):
    windows = []
    for key in ("primary", "secondary"):
        window = bucket.get(key)
        if not isinstance(window, dict):
            continue
        used = number(window.get("usedPercent"))
        minutes = number(window.get("windowDurationMins"))
        reset = number(window.get("resetsAt"))
        windows.append({
            "key": key,
            "name": window_name(minutes, key),
            "minutes": minutes,
            "remaining": None if used is None else max(0, min(100, 100 - used)),
            "resetsAt": reset if reset and reset > 0 else None,
        })
    return windows


def rpc_error(message: str) -> QuotaError:
    text = message.lower()
    if any(s in text for s in ("unauthorized", "401", "403", "account_session_invalid",
                               "not authenticated", "not logged", "sign in", "please log", "token expired")):
        return QuotaError("authentication")
    if any(s in text for s in ("connection", "timed out", "timeout", "dns", "tls", "502", "503", "504", "error sending request")):
        return QuotaError("network")
    return QuotaError("service")


def account_identity(data):
    account = data.get("account")
    if not isinstance(account, dict):
        raise QuotaError("signed_out" if data.get("requiresOpenaiAuth") is not False else "other_provider")
    if account.get("type") != "chatgpt":
        raise QuotaError("api_key" if account.get("type") == "apiKey" else "other_provider")
    email = str(account.get("email") or "").strip()
    plan = str(account.get("planType") or "").strip()
    return account_details(email, plan)


def account_details(email, plan, workspace=""):
    local, separator, domain = email.rpartition("@")
    label = f"{local[:1]}***{local[-1:] if len(local) > 2 else ''}@{domain}" if local and separator and domain else ""
    identity = hashlib.sha256(f"{email.lower()}\0{workspace}".encode("utf-8")).hexdigest() if label or workspace else None
    account = {"label": label, "plan": plan}
    if workspace:
        account["usageKey"] = hashlib.sha256(workspace.encode("utf-8")).hexdigest()
    return account, identity


def jwt_claims(token):
    try:
        payload = token.split(".")[1]
        value = json.loads(base64.urlsafe_b64decode(payload + "=" * (-len(payload) % 4)))
        return value if isinstance(value, dict) else {}
    except (IndexError, TypeError, ValueError):
        return {}


def oauth_credentials(home=None):
    home = home if home is not None else Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
    try:
        auth = json.loads((home / "auth.json").read_text(encoding="utf-8-sig"))
    except (OSError, ValueError):
        return None
    if not isinstance(auth, dict) or auth.get("auth_mode") in ("apikey", "api_key"):
        return None
    tokens = auth.get("tokens")
    if not isinstance(tokens, dict):
        return None
    access = tokens.get("access_token")
    if not isinstance(access, str) or not access.strip():
        return None
    claims = jwt_claims(str(tokens.get("id_token") or ""))
    namespace = claims.get("https://api.openai.com/auth") or {}
    namespace = namespace if isinstance(namespace, dict) else {}
    email = str(claims.get("email") or "").strip()
    workspace = str(tokens.get("account_id") or namespace.get("chatgpt_account_id") or "")
    plan = str(namespace.get("chatgpt_plan_type") or "")
    return access, email, workspace, plan


def same_login(previous, current):
    # Codex can renew a token while a quota request is in flight. Only accept
    # that change if both the unmasked user and workspace are still known.
    if not previous or not current:
        return False
    if previous == current:
        return True
    _, email, workspace, _ = previous
    return bool(email and workspace and email.casefold() == current[1].casefold()
                and workspace == current[2])


def oauth_windows(payload):
    if not isinstance(payload, dict):
        raise QuotaError("unavailable")
    limit = payload.get("rate_limit", payload.get("rateLimit"))
    if not isinstance(limit, dict):
        raise QuotaError("unavailable")
    windows = {}
    for key in ("primary", "secondary"):
        window = limit.get(f"{key}_window", limit.get(f"{key}Window"))
        if isinstance(window, dict):
            seconds = number(window.get("limit_window_seconds", window.get("limitWindowSeconds")))
            windows[key] = {
                "usedPercent": window.get("used_percent", window.get("usedPercent")),
                "windowDurationMins": seconds / 60 if seconds is not None else None,
                "resetsAt": window.get("reset_at", window.get("resetAt")),
            }
    return parse_windows({"rateLimits": windows})


def read_oauth_limits(credentials, timeout, home=None):
    access, email, workspace, plan = credentials
    account, identity = account_details(email, plan, workspace)
    request = Request("https://chatgpt.com/backend-api/wham/usage",
                      headers={"Accept": "application/json", "User-Agent": "Ciallo"})
    request.add_unredirected_header("Authorization", f"Bearer {access}")
    if workspace:
        request.add_unredirected_header("ChatGPT-Account-Id", workspace)
    try:
        with urlopen(request, timeout=timeout) as response:
            payload = json.loads(response.read(256 * 1024))
    except HTTPError as error:
        code = "authentication" if error.code in (401, 403) else "service"
        error.close()
        raise QuotaError(code, account, identity) from None
    except (OSError, URLError, ValueError, HTTPException):
        raise QuotaError("network", account, identity) from None
    if not same_login(credentials, oauth_credentials(home)):
        raise QuotaError("authentication")
    windows = oauth_windows(payload)
    account["plan"] = str(payload.get("plan_type") or payload.get("planType") or plan)
    return {"account": account, "identity": identity, "windows": windows, "source": "oauth"}


def read_limits(timeout: float = 20, cancel: threading.Event | None = None,
                executable: str | None = None) -> dict:
    global _oauth_retry
    if cancel is not None and cancel.is_set():
        raise QuotaError("cancelled")
    credentials = oauth_credentials() if executable is None else None
    start = time.monotonic()
    oauth_failure = None
    if credentials:
        _, email, workspace, plan = credentials
        account, identity = account_details(email, plan, workspace)
    if credentials and (_oauth_retry[0] != identity or start >= _oauth_retry[1]):
        if _oauth_retry[0] != identity:
            _oauth_backoff.reset()
        try:
            reading = read_oauth_limits(credentials, min(5, timeout))
            _oauth_retry = (None, 0.0)
            _oauth_backoff.reset()
            return reading
        except QuotaError as error:
            oauth_failure = error
            if error.code in ("network", "service", "unavailable"):
                _oauth_retry = (identity, time.monotonic() + _oauth_backoff.fail())
        timeout = max(.1, timeout - (time.monotonic() - start))
    try:
        return read_rpc_limits(timeout, cancel, executable)
    except QuotaError as rpc_failure:
        # A failed app-server startup has no account metadata. During HTTP
        # backoff it must not discard a recent reading for the same login.
        if (credentials and identity and rpc_failure.identity in (None, identity)
                and rpc_failure.code in ("connection", "network", "service", "timeout", "not_found", "unavailable")
                and same_login(credentials, oauth_credentials())):
            code = oauth_failure.code if oauth_failure else rpc_failure.code
            raise QuotaError(code, account, identity) from None
        raise


@contextmanager
def _rpc_session(timeout, cancel, executable, home):
    cancel = cancel or threading.Event()
    if cancel.is_set():
        raise QuotaError("cancelled")
    try:
        arguments = [executable or find_codex()]
        if home is not None:
            arguments.extend(["-c", 'cli_auth_credentials_store="file"'])
        process = subprocess.Popen(
            [*arguments, "app-server"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL, bufsize=0,
            env=None if home is None else {**os.environ, "CODEX_HOME": str(home)},
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
    except OSError:
        raise QuotaError("not_found") from None
    # Poll the Windows pipe instead of blocking a reader thread. Codex's
    # descendants can briefly keep its stdout handle after it exits; closing
    # a TextIOWrapper while a reader holds its lock otherwise hangs cleanup.
    peek = ctypes.WinDLL("kernel32", use_last_error=True).PeekNamedPipe
    peek.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32,
                     ctypes.c_void_p, ctypes.POINTER(ctypes.c_uint32), ctypes.c_void_p]
    peek.restype = ctypes.c_int
    handle = msvcrt.get_osfhandle(process.stdout.fileno())
    buffered = bytearray()
    deadline = time.monotonic() + timeout

    def send(message):
        try:
            process.stdin.write((json.dumps(message, ensure_ascii=True) + "\n").encode("utf-8"))
            process.stdin.flush()
        except (OSError, ValueError):
            raise QuotaError("connection") from None

    def receive(until):
        while time.monotonic() < until:
            if cancel.is_set():
                raise QuotaError("cancelled")
            if b"\n" not in buffered:
                available = ctypes.c_uint32()
                if not peek(handle, None, 0, None, ctypes.byref(available), None):
                    raise QuotaError("connection")
                if available.value:
                    chunk = os.read(process.stdout.fileno(), min(available.value, 65536))
                    if not chunk:
                        raise QuotaError("connection")
                    buffered.extend(chunk)
                else:
                    if process.poll() is not None:
                        raise QuotaError("connection")
                    cancel.wait(.05)
                continue
            line, _, rest = buffered.partition(b"\n")
            buffered[:] = rest
            try:
                message = json.loads(line)
            except ValueError:
                continue
            if isinstance(message, dict):
                return message
        raise QuotaError("timeout")

    def result(request_id):
        while True:
            message = receive(deadline)
            if message.get("id") == request_id:
                if "error" in message:
                    raise rpc_error(str(message["error"].get("message", "")))
                value = message.get("result")
                if not isinstance(value, dict):
                    raise QuotaError("service")
                return value

    try:
        send({"id": 1, "method": "initialize", "params": {"clientInfo": {
            "name": "ciallo_codex_quota", "title": "Ciallo Agent 额度", "version": "1.0.0",
        }}})
        result(1)
        send({"method": "initialized", "params": {}})
        yield send, result, receive
    finally:
        if process.poll() is None:
            process.terminate()
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        process.stdin.close()
        process.stdout.close()


def login_codex(home, method, publish):
    """Run one isolated ChatGPT login. The official app-server owns PKCE and the callback."""
    device = method == "device"
    kind = "chatgptDeviceCode" if device else "chatgpt"
    with _rpc_session(30, None, None, home) as (send, result, receive):
        send({"id": 2, "method": "account/login/start", "params": {"type": kind}})
        reply = result(2)
        login_id = reply.get("loginId")
        url = reply.get("verificationUrl" if device else "authUrl")
        code = reply.get("userCode") if device else None
        if (reply.get("type") != kind or not isinstance(login_id, str) or not login_id
                or not isinstance(url, str) or any(ch.isspace() or ord(ch) < 32 for ch in url)
                or (device and (not isinstance(code, str) or not code or len(code) > 32))):
            raise QuotaError("invalid_login")
        parsed = urlsplit(url)
        if parsed.scheme != "https" or parsed.netloc.lower() not in ("auth.openai.com", "chatgpt.com"):
            raise QuotaError("invalid_login")
        if (home / "disabled").exists():
            raise QuotaError("cancelled")
        lifetime = 900 if device else 300
        until = time.monotonic() + lifetime
        publish(home, url, code, lifetime=lifetime)
        while True:
            event = receive(until)
            if event.get("method") != "account/login/completed":
                continue
            params = event.get("params")
            if not isinstance(params, dict) or params.get("loginId") != login_id:
                continue
            if params.get("success") is not True or not oauth_credentials(home):
                raise QuotaError("authentication")
            return


def read_rpc_limits(timeout, cancel, executable, home=None):
    with _rpc_session(timeout, cancel, executable, home) as (send, result, _):
        send({"id": 2, "method": "account/read", "params": {"refreshToken": False}})
        account_reply = result(2)
        account, identity = account_identity(account_reply)
        current = oauth_credentials(home) if executable is None else None
        if current:
            _, email, workspace, _ = current
            rpc_email = str(account_reply["account"].get("email") or "").strip()
            if email and email.casefold() == rpc_email.casefold():
                account, identity = account_details(email, account["plan"], workspace)
        try:
            send({"id": 3, "method": "account/rateLimits/read"})
            windows = parse_windows(result(3))
        except QuotaError as error:
            if error.code == "authentication":
                raise
            raise QuotaError(error.code, account, identity) from None
        if current and not same_login(current, oauth_credentials(home)):
            raise QuotaError("authentication")
        return {"account": account, "identity": identity, "windows": windows, "source": "rpc"}
