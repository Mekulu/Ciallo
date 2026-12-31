"""Read locally connected Agent accounts."""
from concurrent.futures import ThreadPoolExecutor
import base64
import ctypes as c
from datetime import datetime
import getpass
import hashlib
from http.client import HTTPException
import json
import os
from pathlib import Path
import re
import ssl
import subprocess
import time
import urllib.request
from urllib.error import HTTPError
from urllib.request import HTTPSHandler, ProxyHandler, Request, build_opener, urlopen
from urllib.parse import quote

from codex_client import QuotaError, account_details, number, oauth_credentials, read_oauth_limits, read_rpc_limits, same_login
from reader_runtime import RetrySchedule, transient_network

_reader_retry = RetrySchedule(60, 300)
_codex_retry = RetrySchedule(60, 300)
CODEX_TRANSIENT_ERRORS = {"timeout", "network", "service", "unavailable", "connection"}


def configure_network(data_dir):
    config = read_json(Path(data_dir) / 'config.json').get('netProxy') or {}
    mode = config.get('mode', 'system')
    if mode == 'none':
        proxies = {}
    elif mode == 'manual':
        address = str(config.get('address') or '').strip()
        if config.get('kind', 'http') != 'http' or address.startswith(('socks:', 'socks5:')):
            raise ValueError('账号查询请在网络设置中选择 HTTP 代理')
        address = address if '://' in address else 'http://' + address
        proxies = {'http': address, 'https': address}
    else:
        # urllib on Windows otherwise skips registry proxies whenever NO_PROXY
        # alone is present in the launch environment.
        registry = getattr(urllib.request, 'getproxies_registry', lambda: {})()
        proxies = {**registry, **urllib.request.getproxies_environment()}
    urllib.request.install_opener(build_opener(ProxyHandler(proxies)))


def read_json(path):
    try:
        value = json.loads(path.read_text(encoding="utf-8-sig"))
        return value if isinstance(value, dict) else {}
    except (OSError, ValueError):
        return {}


def timestamp(value):
    if isinstance(value, str):
        try:
            value = float(value) if value.isdigit() else datetime.fromisoformat(value).timestamp()
        except (OSError, ValueError):
            return None
    value = number(value)
    return (value / 1000 if value > 20_000_000_000 else value) if value and value > 0 else None


def numeric(value):
    if isinstance(value, str):
        try:
            value = float(value)
        except ValueError:
            return None
    return number(value)


def request_json(url, *, token=None, headers=None, body=None, opener=urlopen, timeout=6):
    request = Request(url, data=json.dumps(body).encode() if body is not None else None,
                      headers={"Accept": "application/json"})
    for key, value in (headers or {}).items():
        request.add_unredirected_header(key, value)
    if token:
        request.add_unredirected_header("Authorization", f"Bearer {token}")
    try:
        with opener(request, timeout=timeout) as response:
            payload = json.loads(response.read(256 * 1024))
            return payload if isinstance(payload, dict) else {}
    except HTTPException as error:
        raise OSError("incomplete HTTP response") from error


def percentage(name, used, resets=None, minutes=None, key=None):
    return {"key": key, "name": name, "minutes": minutes,
            "remaining": 100 - min(100, max(0, used)), "resetsAt": timestamp(resets)}


def reading(source, windows, email="", plan=""):
    if not windows:
        return None
    return {"status": "live", "source": source, "sampledAt": time.time(), "windows": windows,
            "account": account_details(email, plan)[0] if email or plan else None}


def claude_token():
    supplied = os.environ.get("CLAUDE_CODE_OAUTH_TOKEN", "").strip()
    if supplied:
        return supplied, ""
    folder = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
    file = read_json(folder / ".credentials.json")
    oauth = file.get("claudeAiOauth") or file.get("oauth") or file
    if isinstance(oauth, dict) and isinstance(oauth.get("accessToken"), str) and oauth["accessToken"].strip():
        return oauth["accessToken"], str(oauth.get("subscriptionType") or "")
    return None


def claude_windows(payload):
    windows = []
    for field, key in (("five_hour", "5h"), ("seven_day", "week")):
        window = payload.get(field)
        if isinstance(window, dict):
            used = numeric(window.get("utilization", window.get("used_percent")))
            if used is not None:
                windows.append(percentage(field, used, window.get("resets_at"), key=key))
    return windows


def read_claude():
    credentials = claude_token()
    if not credentials:
        return None
    token, plan = credentials
    try:
        usage = request_json("https://api.anthropic.com/api/oauth/usage", token=token,
                             headers={"anthropic-beta": "oauth-2025-04-20", "User-Agent": "Ciallo"})
        windows = claude_windows(usage)
        if not windows:
            return None
        profile = request_json("https://api.anthropic.com/api/oauth/profile", token=token,
                               headers={"User-Agent": "Ciallo"})
    except HTTPError as error:
        if error.code in (401, 403):
            return {"status": "authentication"}
        raise
    account = profile.get("account") or {}
    email = str(account.get("email") or account.get("email_address") or "").strip()
    if "@" not in email or credentials != claude_token():
        return None
    return reading("oauth", windows, email, plan)


def opencode_key():
    inline = os.environ.get("OPENCODE_AUTH_CONTENT", "")
    document = None
    if inline:
        try:
            document = json.loads(inline)
        except ValueError:
            pass
    if document is None:
        home = Path(os.environ.get("HOME") or Path.home())
        root = Path(os.environ.get("XDG_DATA_HOME") or home / ".local" / "share")
        document = read_json(root / "opencode" / "auth.json")
    entry = document.get("opencode-go") if isinstance(document, dict) else None
    return entry.get("key") if isinstance(entry, dict) and entry.get("type") == "api" else None


def opencode_windows(payload):
    usage = payload.get("usage") or {}
    windows = []
    for field, key, minutes in (("rolling", "5h", 300), ("weekly", "week", 10080), ("monthly", "month", 43200)):
        value = usage.get(field) or {}
        used = numeric(value.get("percent"))
        if used is None and value.get("status") == "rate-limited":
            used = 100
        if used is not None:
            windows.append(percentage(field, used, value.get("resetsAt"), minutes, key))
    return windows if {"5h", "week"}.issubset({window["key"] for window in windows}) else []


def read_opencode():
    key = opencode_key()
    if not isinstance(key, str) or not key.strip():
        return None
    payload = request_json("https://opencode.ai/zen/go/v1/usage", token=key)
    return reading("api", opencode_windows(payload), plan="Go") if opencode_key() == key else None


def deepseek_key():
    return os.environ.get("DEEPSEEK_API_KEY", "").strip() or os.environ.get("DEEPSEEK_KEY", "").strip()


def read_deepseek():
    key = deepseek_key()
    if not key:
        return None
    payload = request_json("https://api.deepseek.com/user/balance", token=key)
    balances = [(numeric(row.get("total_balance")), row.get("currency"))
                for row in payload.get("balance_infos") or [] if isinstance(row, dict)]
    funded = [(amount, currency) for amount, currency in balances
              if amount is not None and currency in ("CNY", "USD")]
    if not funded or deepseek_key() != key:
        return None
    amount, currency = max(funded, key=lambda row: (row[0], row[1] == "USD"))
    return reading("api", [{"key": "balance", "amount": amount, "currency": currency}], plan="Pay as you go")


def antigravity_windows(payload):
    summary = payload.get("response") or payload.get("summary") or payload
    windows = []
    for group in summary.get("groups") or []:
        name = str(group.get("displayName") or "Antigravity")
        for bucket in group.get("buckets") or []:
            disabled = bucket.get("disabled") is True
            remaining = numeric(bucket.get("remainingFraction"))
            nested = bucket.get("remaining")
            if remaining is None and isinstance(nested, dict):
                remaining = numeric(nested.get("remainingFraction", nested.get("value") if nested.get("case") == "remainingFraction" else None))
            if remaining is None and not disabled:
                continue
            cadence = str(bucket.get("window") or bucket.get("bucketId") or bucket.get("displayName") or "").lower()
            cadence = "Weekly" if "week" in cadence else "5h" if any(mark in cadence for mark in ("5h", "5-hour", "session", "five")) else ""
            key = 'week' if cadence == 'Weekly' else '5h' if cadence == '5h' else None
            minutes = 10080 if key == 'week' else 300 if key == '5h' else None
            if disabled:
                windows.append({'key':key,'name':f'{name} {cadence}'.strip(),'minutes':minutes,
                                'remaining':None,'disabled':True,'resetsAt':timestamp(bucket.get('resetTime')),
                                'reason':'weekly_exhausted' if any(numeric(b.get('remainingFraction')) == 0 and 'week' in str(b.get('window','')).lower() for b in group.get('buckets',[])) else 'unavailable'})
            else:
                windows.append(percentage(f"{name} {cadence}".strip(), 100 - remaining * 100, bucket.get("resetTime"), minutes, key))
            windows[-1]['group'] = name
    return windows


def antigravity_hubs(folder):
    # Hub keeps discovery files across restarts. Match both loopback listeners
    # to the recorded PID before using its session header, over HTTPS only.
    if not folder.is_dir():
        return
    netstat = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32/netstat.exe"
    result = subprocess.run([str(netstat), "-ano", "-p", "tcp"], capture_output=True,
                            timeout=3, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    listeners = {}
    for line in result.stdout.splitlines():
        fields = line.split()
        if len(fields) != 5 or fields[2] != b"0.0.0.0:0" or not fields[1].startswith(b"127.0.0.1:"):
            continue
        port = fields[1].split(b":")[-1]
        if port.isdigit() and fields[4].isdigit():
            listeners[int(port)] = int(fields[4])
    for http, pid in listeners.items():
        path = folder / f"hub_{http}.json"
        if not path.is_file():
            continue
        info = read_json(path)
        https, token = info.get("httpsPort"), info.get("csrfToken")
        if (pid and info.get("pid") == pid and info.get("httpPort") == http
                and type(https) is int and https != http and listeners.get(https) == pid
                and isinstance(token, str) and token.isascii() and token.isprintable() and token):
            yield "https", https, token, True


def antigravity_endpoints():
    try:
        yield from antigravity_hubs(Path.home() / ".gemini/antigravity/daemon")
    except (OSError, subprocess.SubprocessError):
        pass
    # Older IDE and CLI installations advertise their endpoints via process flags.
    powershell = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32/WindowsPowerShell/v1.0/powershell.exe"
    script = r"""
    $rows = Get-CimInstance Win32_Process -Filter "Name LIKE 'language_server%' OR Name LIKE 'language-server%' OR Name LIKE 'agy%' OR Name LIKE 'antigravity%'"
    foreach ($row in $rows) {
      $line = $row.CommandLine
      if ($line -notmatch '(?i)antigravity|[\\/]agy(?:\.exe)?(?:\s|$)') { continue }
      foreach ($port in @(Get-NetTCPConnection -OwningProcess $row.ProcessId -State Listen -ErrorAction SilentlyContinue)) {
        if ($port.LocalAddress -in @('127.0.0.1','0.0.0.0','::1','::')) { "$($port.LocalPort) $line" }
      }
    }
    """
    result = subprocess.run([str(powershell), "-NoProfile", "-NonInteractive", "-Command", script],
                            capture_output=True, timeout=7, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    for line in result.stdout.decode(errors="replace").splitlines():
        port, _, command = line.partition(" ")
        if not port.isascii() or not port.isdecimal() or not 0 < int(port) < 65536:
            continue
        csrf = re.search(r'--csrf_token(?:=|\s+)["\']?([^\s"\']+)', command)
        if csrf is None and not re.search(r'(?i)antigravity[-_]cli|[\\/]agy(?:\.exe)?(?:["\s]|$)', command):
            continue
        for scheme in ("https", "http"):
            yield scheme, port, csrf[1] if csrf else None, False


def read_antigravity():
    deadline = None
    # The installed language server presents a local self-signed certificate.
    opener = build_opener(ProxyHandler({}), HTTPSHandler(context=ssl._create_unverified_context())).open
    for scheme, port, csrf, hub in antigravity_endpoints():
        if deadline is None:
            deadline = time.monotonic() + 6
        url = f"{scheme}://127.0.0.1:{port}/exa.language_server_pb.LanguageServerService"
        headers = {"Content-Type": "application/json", "Connect-Protocol-Version": "1"}
        if csrf:
            headers["X-Codeium-CSRF-Token"] = csrf
        if time.monotonic() >= deadline:
            return None
        try:
            try:
                summary = request_json(url + "/RetrieveUserQuotaSummary", headers=headers,
                                       body={"forceRefresh": True}, opener=opener, timeout=3 if hub else .9)
            except (OSError, ValueError):
                summary = {}
            windows = antigravity_windows(summary)
            try:
                status = request_json(url + "/GetUserStatus", headers=headers,
                                      body={"metadata": {"ideName": "antigravity", "extensionName": "antigravity", "locale": "en"}},
                                      opener=opener, timeout=3 if hub else .9).get("userStatus") or {}
            except (OSError, ValueError):
                status = {}
            if not windows:
                models = (status.get("cascadeModelConfigData") or {}).get("clientModelConfigs") or []
                pools = {}
                for model in models:
                    info = model.get("quotaInfo") or {}
                    left = numeric(info.get("remainingFraction"))
                    if left is None:
                        continue
                    label = str(model.get("label") or "").lower()
                    pool = "Gemini Pro" if "gemini" in label and "pro" in label else "Gemini Flash" if "gemini" in label and "flash" in label else "Claude"
                    candidate = percentage(pool, 100 - left * 100, info.get("resetTime"))
                    if pool not in pools or candidate["remaining"] < pools[pool]["remaining"]:
                        pools[pool] = candidate
                windows = list(pools.values())
            if windows:
                result = reading("rpc", windows, str(status.get("email") or ""), str((status.get("userTier") or {}).get("name") or ""))
                if not (result.get("account") or {}).get("label"):
                    result["label"] = "本机账号"
                return result
        except (OSError, ValueError):
            continue
    return None


class AuthCipherMode(c.Structure):
    _fields_ = [
        ("size", c.c_ulong), ("version", c.c_ulong), ("nonce", c.c_void_p), ("nonce_size", c.c_ulong),
        ("data", c.c_void_p), ("data_size", c.c_ulong), ("tag", c.c_void_p), ("tag_size", c.c_ulong),
        ("mac", c.c_void_p), ("mac_size", c.c_ulong), ("aad_size", c.c_ulong),
        ("input_size", c.c_ulonglong), ("flags", c.c_ulong),
    ]


def decrypt_zcode(value):
    if not isinstance(value, str) or not value.startswith("enc:v1:"):
        return None
    try:
        nonce, tag, encrypted = [base64.urlsafe_b64decode(part + "=" * (-len(part) % 4))
                                 for part in value.removeprefix("enc:v1:").split(".")]
    except ValueError:
        return None
    if len(nonce) != 12 or len(tag) != 16 or not encrypted:
        return None
    secret = os.environ.get("ZCODE_CREDENTIAL_SECRET", "").strip() or (
        f"zcode-credential-fallback:win32:{Path.home()}:{getpass.getuser()}")
    key = hashlib.sha256(secret.encode()).digest()
    bcrypt = c.WinDLL("bcrypt")
    algorithm, handle = c.c_void_p(), c.c_void_p()
    if bcrypt.BCryptOpenAlgorithmProvider(c.byref(algorithm), c.c_wchar_p("AES"), None, 0):
        return None
    try:
        mode = c.create_unicode_buffer("ChainingModeGCM")
        if bcrypt.BCryptSetProperty(algorithm, c.c_wchar_p("ChainingMode"), mode, c.sizeof(mode), 0):
            return None
        if bcrypt.BCryptGenerateSymmetricKey(algorithm, c.byref(handle), None, 0, c.c_char_p(key), len(key), 0):
            return None
        nonce_buffer, tag_buffer = c.create_string_buffer(nonce), c.create_string_buffer(tag)
        auth = AuthCipherMode(c.sizeof(AuthCipherMode), 1, c.addressof(nonce_buffer), len(nonce),
                              None, 0, c.addressof(tag_buffer), len(tag))
        result, written = c.create_string_buffer(len(encrypted)), c.c_ulong()
        if bcrypt.BCryptDecrypt(handle, c.c_char_p(encrypted), len(encrypted), c.byref(auth),
                                None, 0, result, len(result), c.byref(written), 0):
            return None
        return result.raw[:written.value].decode()
    finally:
        if handle.value:
            bcrypt.BCryptDestroyKey(handle)
        bcrypt.BCryptCloseAlgorithmProvider(algorithm, 0)


def zcode_connection():
    root = Path(os.environ.get("ZCODE_DATA_BASE_DIR") or os.environ.get("HOME") or Path.home()) / ".zcode" / "v2"
    settings, registry = read_json(root / "setting.json"), read_json(root / "config.json")
    family = settings.get("providerFamilyDomain")
    if family not in ("zai", "bigmodel"):
        return None
    kind = ((settings.get("providerFamilyConnectionSelections") or {}).get(family) or {}).get("kind")
    if kind in ("start-plan", "individual-coding-plan", "team-coding-plan"):
        slot = "start-plan" if kind == "start-plan" else "coding-plan"
        provider_id = f"builtin:{family}-{slot}"
    elif not kind:
        selected = (settings.get("modelProviderFamilySelectedKeys") or {}).get(family) or ""
        provider_id = selected.partition(":")[2]
        slot = "start-plan" if provider_id == f"builtin:{family}-start-plan" else "coding-plan"
    else:
        return None
    if provider_id != f"builtin:{family}-{slot}":
        return None
    provider = (registry.get("provider") or {}).get(provider_id)
    if not isinstance(provider, dict) or provider.get("enabled") is False:
        return None
    store = read_json(root / "credentials.json")
    profile_key = f"oauth:{family}:user_info"
    profile = json.loads(decrypt_zcode(store.get(profile_key)) or "{}")
    identity = str(profile.get("id") or profile.get("user_id") or "").strip()
    if slot == "start-plan":
        token = decrypt_zcode(store.get("zcodejwttoken"))
    elif identity and kind:
        name = f"account-provider:coding-plan:account:{family}-{kind}:account:{quote(identity, safe='')}:api-key"
        token = decrypt_zcode(store.get(name))
    else:
        token = None
    # An existing encrypted profile is authoritative even if it cannot be read.
    if not token and profile_key not in store:
        token = (provider.get("options") or {}).get("apiKey")
    device = read_json(root / "telemetry-state.json").get("deviceMid") if slot == "start-plan" else None
    return (family, slot, token, device) if isinstance(token, str) and token.strip() else None


def zcode_windows(payload, slot):
    data = payload.get("data") or {}
    windows = []
    if slot == "start-plan":
        for bucket in data.get("balances") or []:
            total, left = numeric(bucket.get("total_units")), numeric(bucket.get("remaining_units"))
            used = numeric(bucket.get("used_units"))
            if total and total > 0 and (left is not None or used is not None):
                percent = (total - left if left is not None else used) / total * 100
            else:
                percent = numeric(bucket.get("percentage"))
            if percent is not None:
                windows.append(percentage(str(bucket.get("show_name") or "Start Plan"), percent,
                                          bucket.get("expires_at") or bucket.get("period_end")))
        return windows
    for limit in data.get("limits") or []:
        kind = limit.get("type", limit.get("limit_type"))
        if kind not in ("TOKENS_LIMIT", "CREDIT_LIMIT", "TIME_LIMIT"):
            continue
        total, left, used = (numeric(limit.get(key)) for key in ("usage", "remaining", "currentValue"))
        if total and total > 0 and (left is not None or used is not None):
            percent = max(total - left if left is not None else 0, used or 0) / total * 100
        else:
            percent = numeric(limit.get("percentage", limit.get("usedPercent")))
        if percent is None:
            continue
        unit, count = numeric(limit.get("unit")), numeric(limit.get("number"))
        minutes = count * {5: 1, 3: 60, 1: 1440, 6: 10080}.get(unit, 0) if count else None
        key = "5h" if minutes == 300 else "week" if minutes == 10080 else "month" if minutes == 43200 else None
        windows.append(percentage("MCP" if kind == "TIME_LIMIT" else "GLM", percent,
                                  limit.get("nextResetTime") or limit.get("next_reset_time"), minutes, key))
    return windows


def read_zcode():
    connection = zcode_connection()
    if not connection:
        return None
    family, slot, token, device = connection
    if slot == "start-plan":
        if not isinstance(device, str) or not device:
            return None
        payload = request_json("https://zcode.z.ai/api/v1/zcode-plan/billing/balance",
                               token=token, headers={"X-Device-Mid": device})
    else:
        host = "https://open.bigmodel.cn" if family == "bigmodel" else "https://api.z.ai"
        payload = request_json(host + "/api/monitor/usage/quota/limit", token=token)
    if zcode_connection() == connection:
        return reading("local", zcode_windows(payload, slot),
                       plan="Start Plan" if slot == "start-plan" else "Coding Plan")
    return None


def read_tracked(home):
    try:
        folders = sorted(home.iterdir())
    except OSError:
        return []
    def read_one(folder):
        if not folder.is_dir() or not re.fullmatch(r"[0-9]+", folder.name) or (folder / "disabled").exists():
            return None
        try:
            if (folder / 'pending').exists() and time.time() - (folder / 'pending').stat().st_mtime < 950:
                return None
        except OSError:
            return None
        auth = oauth_credentials(folder)
        row = {"id": folder.name, "status": "pending"}
        if auth:
            row["status"] = "unavailable"
            row["account"], expected = account_details(auth[1], auth[3], auth[2])
            row["identity"] = expected
            version = hashlib.sha256(auth[0].encode()).digest()
            try:
                if not _codex_retry.ready(folder, version):
                    return row if not (folder / 'disabled').exists() else None
                try:
                    result = read_oauth_limits(auth, 5, folder)
                except QuotaError:
                    result = read_rpc_limits(12, None, None, folder)
                if expected and result["identity"] == expected and same_login(auth, oauth_credentials(folder)):
                    row.update(reading("tracked", result["windows"]), account=result["account"], identity=expected)
                _codex_retry.reset(folder)
            except QuotaError as error:
                row["status"] = error.code
                if error.code in CODEX_TRANSIENT_ERRORS:
                    _codex_retry.fail(folder, version)
        return row if not (folder / 'disabled').exists() else None
    with ThreadPoolExecutor(max_workers=4) as pool:
        return [row for row in pool.map(read_one, folders) if row]


def read_accounts(data_dir):
    configure_network(data_dir)
    from tracked_accounts import read_all
    readers = {"claude": read_claude, "opencode": read_opencode, "dsh": read_deepseek,
               "agy": read_antigravity, "zcode": read_zcode,
               "codexTracked": lambda: read_tracked(data_dir / "tracked-codex"),
               "tracked": lambda: read_all(data_dir)}
    with ThreadPoolExecutor(max_workers=len(readers)) as pool:
        futures = {agent: pool.submit(read) for agent, read in readers.items()
                   if _reader_retry.ready((data_dir, agent))}
        results = {}
        for agent, future in futures.items():
            try:
                value = future.result()
            except HTTPError as error:
                if transient_network(error):
                    _reader_retry.fail((data_dir, agent))
                error.close()
                continue
            except OSError as error:
                if transient_network(error):
                    _reader_retry.fail((data_dir, agent))
                continue
            except (ValueError, TypeError, AttributeError, subprocess.SubprocessError):
                continue
            _reader_retry.reset((data_dir, agent))
            if value:
                results[agent] = value
        return results
