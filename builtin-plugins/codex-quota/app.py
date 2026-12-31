"""Ciallo Agent quota reader using only the Python standard library."""
from __future__ import annotations

import argparse
from http.client import HTTPException
import json
import math
import os
from pathlib import Path
import subprocess
import threading
import time
from urllib.error import URLError
from urllib.request import ProxyHandler, build_opener

from codex_client import QuotaError, read_limits
from agent_accounts import configure_network, read_accounts, read_json, request_json
from reader_runtime import Backoff

HERE = Path(__file__).resolve().parent
WIDGET_ID = "codex-quota"
COLOR = "#a78bfa"
REFRESH_SECONDS = 5
ACCOUNT_REFRESH_SECONDS = 60
STATUS_DIR = HERE
def write_status(folder, value):
    target = folder / 'status.json'
    temp = folder / f'status.{os.getpid()}.tmp'
    try:
        temp.write_text(json.dumps(value, ensure_ascii=False, indent=2), encoding='utf-8')
        for attempt in range(4):
            try:
                os.replace(temp, target)
                return True
            except PermissionError:
                if attempt == 3:
                    raise
                time.sleep(.05)
    except OSError:
        return False

def default_plugin_dir():
    data = os.environ.get("WAKUWAKU_USER_DATA")
    return (Path(data) if data else HERE.parent.parent / "wakuwaku-data") / "builtin-plugins/codex-quota"
ERRORS = {
    "not_found": "未找到 Codex，请先启动 Codex",
    "authentication": "请在 Codex 中重新登录",
    "signed_out": "请先登录 Codex 账号",
    "api_key": "当前使用 API Key",
    "other_provider": "当前来源未提供 ChatGPT 订阅额度",
    "unavailable": "当前账号未提供额度窗口",
    "network": "网络连接失败，稍后重试",
    "timeout": "读取超时，稍后重试",
    "connection": "Codex 连接中断，稍后重试",
    "service": "额度服务暂不可用",
    "stale": "数据尚未刷新",
}
TRANSIENT_ERRORS = {"network", "timeout", "connection", "service", "not_found", "unavailable"}


def percent(value):
    return "NA" if value is None else f"{value:g}%"


def reset_in(timestamp, now):
    if timestamp is None:
        return "NA"
    minutes = math.ceil((timestamp - now) / 60)
    if minutes <= 0:
        return "正在重置"
    days, rest = divmod(minutes, 1440)
    hours, mins = divmod(rest, 60)
    if days:
        return f"{days}天{hours}小时后"
    if hours:
        return f"{hours}小时{mins}分后"
    return f"{mins}分钟后"


def make_widget(snapshot=None, error=None, now=None, account=None, identity=None):
    now = time.time() if now is None else now
    base = {"id": WIDGET_ID, "label": "Agent 额度", "color": COLOR}
    stale = snapshot is not None and now - snapshot["at"] > 300
    if stale and not error:
        error = "stale"
    keep = bool(snapshot and error in TRANSIENT_ERRORS and not stale)
    if snapshot is None or error:
        rows = [{"name": f'{w["name"]}剩余', "value": "NA"} for w in snapshot["windows"]] if snapshot else []
        rows.append({"name": "状态", "text": ERRORS.get(error, "正在连接 Codex")})
        base.update(value="NA" if error else "查询中…", detail={
            "sizes": ["s", "m", "l"],
            "extra": f"{REFRESH_SECONDS}秒后重试" if error else "正在读取当前账号额度",
            "rows": rows,
        })
        base["view"] = {"status": "cached" if keep else error or "loading", "account": account,
                        "identity": snapshot.get("identity") if keep else identity,
                        "windows": snapshot["windows"] if keep else [],
                        "sampledAt": snapshot["at"] if keep else None}
        return base
    rows, values = [], []
    expired = False
    short = {"primary": "5H", "secondary": "WK"}
    for w in snapshot["windows"]:
        reset = w["resetsAt"]
        passed = reset is not None and reset <= now
        expired = expired or passed
        value = "NA" if passed else percent(w["remaining"])
        values.append(f'{short.get(w["key"], w["name"])} {value}')
        rows.extend([
            {"name": f'{w["name"]}剩余', "value": value},
            {"name": f'{w["name"]}重置', "value": reset_in(reset, now)},
        ])
    clocks = []
    for w in snapshot["windows"]:
        left = reset_in(w["resetsAt"], now).replace("小时", "时").replace("分钟", "分").removesuffix("后")
        clocks.append(f'{"5H" if w["key"] == "primary" else "周"} {left}')
    extra = "重置后正在刷新" if expired else "重置 " + " · ".join(clocks)
    base.update(value=" · ".join(values), view={"status": "live", "account": snapshot.get("account"),
        "source": snapshot.get("source"), "identity": snapshot.get("identity"),
        "sampledAt": snapshot["at"], "windows": [
        {"name": w["name"], "minutes": w.get("minutes"), "remaining": w["remaining"], "resetsAt": w["resetsAt"]}
        for w in snapshot["windows"]
    ]}, detail={"sizes": ["s", "m", "l"], "rows": rows, "extra": extra})
    return base


class Ciallo:
    def __init__(self, port, plugin_dir=None):
        self.base = f"http://127.0.0.1:{port}"
        self.http = build_opener(ProxyHandler({}))
        self.plugin_dir = Path(plugin_dir).expanduser().resolve() if plugin_dir else default_plugin_dir()
        # The local Codex query starts before the other account readers.
        # Install the configured proxy before either thread can use urlopen.
        try:
            configure_network(self.plugin_dir.parent.parent)
        except (ValueError, OSError):
            # A proxy unsupported by urllib must not prevent the worker starting.
            pass

    def get(self, path):
        with self.http.open(self.base + path, timeout=2) as response:
            return json.load(response)

    def health(self):
        try:
            data = self.get("/health")
            return data if isinstance(data, dict) and data.get("app") == "wakuwaku" and data.get("ok") else None
        except (OSError, ValueError, HTTPException):
            return None

    def publish(self, payload):
        if payload.get("remove"):
            payload = make_widget(error="connection")
            payload["detail"]["extra"] = "额度读取器已停止"
        data = {"at": int(time.time() * 1000), "widget": payload}
        content = "globalThis.deliverCodexQuota(" + json.dumps(data, ensure_ascii=True) + ");\n"
        self.plugin_dir.mkdir(parents=True, exist_ok=True)
        temp = self.plugin_dir / "snapshot.tmp"
        temp.write_text(content, encoding="utf-8")
        os.replace(temp, self.plugin_dir / "snapshot.js")


def command(action, state_dir=None):
    folder = state_dir or HERE
    value = {"id": time.time_ns(), "action": action}
    temp = folder / f"control-{os.getpid()}.tmp"
    temp.write_text(json.dumps(value), encoding="utf-8")
    os.replace(temp, folder / "control.json")


def read_command(state_dir=None):
    try:
        return json.loads(((state_dir or HERE) / "control.json").read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


class Lease:
    def __init__(self, state_dir=None):
        self.state_dir = state_dir

    def __enter__(self):
        import msvcrt
        self.file = ((self.state_dir or HERE) / "quota.lock").open("a+b")
        if self.file.tell() == 0:
            self.file.write(b"\0")
            self.file.flush()
        self.file.seek(0)
        try:
            msvcrt.locking(self.file.fileno(), msvcrt.LK_NBLCK, 1)
        except OSError:
            self.file.close()
            raise RuntimeError("already_running") from None
        return self

    def __exit__(self, *_):
        self.file.close()


def reset_notice(previous, windows, now):
    """A window's quota came back: it was reset, or a new one began."""
    if not previous:
        return None
    before = {w["key"]: w for w in previous.get("windows", [])}
    for window in windows:
        old = before.get(window["key"])
        if not old:
            continue
        remaining, was = window.get("remaining"), old.get("remaining")
        resets, resets_before = window.get("resetsAt"), old.get("resetsAt")
        rolled = resets is not None and resets_before is not None and resets - resets_before > 300
        jumped = remaining is not None and was is not None and remaining - was >= 10
        if rolled or jumped:
            name = "周" if window["name"] == "每周" else window["name"]
            left = f"，剩 {remaining:g}%" if remaining is not None else ""
            return f"{name}额度已刷新{left}"
    return None


def save_usage_json(target, value):
    temp = target.with_suffix(".tmp")
    temp.write_text(json.dumps(value, separators=(",", ":")), encoding="utf-8")
    os.replace(temp, target)


def update_usage_environment(data_dir):
    target = data_dir / "usage-environment.json"
    value = read_json(target)
    now = time.time()
    services = value.setdefault("services", {})
    notices = []
    for name, url in (("OpenAI", "https://status.openai.com"), ("Claude", "https://status.claude.com")):
        if now - services.get(name, {}).get("at", 0) < 300:
            continue
        try:
            if name == "OpenAI":
                rows = request_json(url + "/api/v2/components.json", timeout=4)["components"]
                rows = [r for r in rows if r["name"].startswith("Codex") or r["name"] == "CLI"]
                order = {"operational": 0, "degraded_performance": 1, "under_maintenance": 1,
                         "partial_outage": 2, "major_outage": 3}
                component = max(rows, key=lambda r: order.get(r["status"], 0))
                level = order.get(component["status"], 0)
                status = {"indicator": ("none", "minor", "major", "critical")[level],
                          "description": "All Systems Operational" if not level else
                          f'{component["name"]}: {component["status"].replace("_", " ")}'}
            else:
                status = request_json(url + "/api/v2/status.json", timeout=4)["status"]
            previous = services.get(name, {})
            if status.get("indicator") in ("minor", "major", "critical") and (
                    previous.get("indicator"), previous.get("description")) != (
                    status.get("indicator"), status.get("description")):
                notices.append(f"{name} 服务异常")
            services[name] = dict(status, at=now)
        except (OSError, ValueError, TypeError, KeyError):
            continue
    save_usage_json(target, value)
    return notices


def low_quota_notices(data_dir, local, accounts):
    target = data_dir / "quota-noticed.json"
    seen = read_json(target)
    now = time.time()
    previous = {key: at for key, at in seen.items() if isinstance(at, (int, float)) and at > now}
    seen = previous.copy()
    labels = {"codex":"Codex", "claude":"Claude", "agy":"Antigravity", "opencode":"OpenCode"}
    rows = [("codex", local)] + [(key, accounts.get(key)) for key in labels if key != "codex"]
    rows += [("codex", row) for row in accounts.get("codexTracked", [])]
    rows += [(row.get("provider"), row) for row in accounts.get("tracked", [])]
    notices = []
    for provider, row in rows:
        if not row or row.get("status", "live") != "live":
            continue
        at = row.get("sampledAt", row.get("at"))
        identity = row.get("identity") or row.get("id") or (row.get("account") or {}).get("label")
        if not identity or not isinstance(at, (int, float)) or now - at > 180:
            continue
        for window in row.get("windows", []):
            remaining, reset = window.get("remaining"), window.get("resetsAt")
            if (window.get("disabled") or not (window.get("minutes") == 300 or window.get("key") == "5h") or
                    not isinstance(remaining, (int, float)) or not 0 <= remaining <= 15 or
                    not isinstance(reset, (int, float)) or reset <= now):
                continue
            key = f"{provider}:{identity}:{window.get('group','')}:{int(reset//60)}"
            if key in seen:
                continue
            seen[key] = reset + 60
            notices.append(f"{labels.get(provider, provider)} 5H 额度剩余 {remaining:g}%")
    if seen != previous:
        save_usage_json(target, seen)
    return notices


class Worker:
    def __init__(self, app, refresh, timeout, state_dir=None):
        self.app, self.refresh, self.timeout = app, refresh, timeout
        self.cancel = threading.Event()
        self.lock = threading.Lock()
        self.snapshot = None
        self.account = None
        self.identity = None
        self.error = None
        self.notice = None
        self.revision = 0
        self.query = None
        self.next_read = 0
        self.read_backoff = Backoff(refresh, 300)
        self.accounts = {}
        self.accounts_query = None
        self.next_accounts = 0
        self.state_dir = state_dir

    def read(self):
        try:
            reading = read_limits(timeout=self.timeout, cancel=self.cancel)
            windows = reading["windows"]
            now = time.time()
            with self.lock:
                previous = self.snapshot if reading["identity"] and self.snapshot and self.snapshot.get("identity") == reading["identity"] else None
                notice = reset_notice(previous, windows, now)
                self.snapshot = {"at": now, **reading}
                self.account = reading["account"]
                self.identity = reading["identity"]
                if notice or previous is None:
                    self.notice = notice
                self.error = None
                self.revision += 1
                self.read_backoff.reset()
        except QuotaError as error:
            if error.code != "cancelled":
                with self.lock:
                    if not (error.code in TRANSIENT_ERRORS and error.identity and self.snapshot
                            and self.snapshot.get("identity") == error.identity):
                        self.snapshot = None
                    self.account = error.account
                    self.identity = error.identity
                    self.notice = None
                    self.error = error.code
                    self.revision += 1
                    if error.code in TRANSIENT_ERRORS:
                        delay = self.read_backoff.fail()
                    else:
                        self.read_backoff.reset()
                        delay = self.refresh
                    self.next_read = time.monotonic() + delay

    def run(self):
        folder = self.state_dir or HERE
        current_command = read_command(folder).get("id")
        next_post, posted_revision, missed = 0, -1, 0
        next_delivery = 0
        delivery_backoff = Backoff(.5, 30)
        try:
            while not self.cancel.is_set():
                state = self.app.health()
                if not state:
                    missed += 1
                    if missed >= 3:
                        break
                    self.cancel.wait(2)
                    continue
                missed = 0
                control = read_command(folder)
                if control.get("id") != current_command:
                    current_command = control.get("id")
                    if control.get("action") == "stop":
                        break
                    if control.get("action") == "refresh":
                        with self.lock:
                            self.next_read = 0
                            self.next_accounts = 0
                now = time.monotonic()
                with self.lock:
                    due = self.next_read <= now
                if due and (self.query is None or not self.query.is_alive()):
                    with self.lock:
                        self.next_read = now + self.refresh
                    self.query = threading.Thread(target=self.read, daemon=True)
                    self.query.start()
                if (isinstance(self.app, Ciallo) and now >= self.next_accounts
                        and (self.accounts_query is None or not self.accounts_query.is_alive())):
                    self.next_accounts = now + ACCOUNT_REFRESH_SECONDS
                    self.accounts_query = threading.Thread(target=self.read_agent_accounts, daemon=True)
                    self.accounts_query.start()
                with self.lock:
                    snapshot, error, revision, account, accounts = self.snapshot, self.error, self.revision, self.account, self.accounts
                    identity = self.identity
                if now >= next_delivery and (revision != posted_revision or now >= next_post):
                    with self.lock:
                        notice = self.notice
                    payload = make_widget(snapshot, error, account=account, identity=identity)
                    payload["view"]["agentAccounts"] = accounts
                    if notice:
                        payload["notice"] = notice
                    delivery_error = None
                    try:
                        self.app.publish(payload)
                        with self.lock:
                            if self.notice == notice:
                                self.notice = None
                        next_post, posted_revision = now + self.refresh, revision
                        next_delivery = 0
                        delivery_backoff.reset()
                    except (OSError, ValueError, URLError) as failure:
                        delivery_error = str(failure)
                        next_delivery = now + delivery_backoff.fail()
                    status = {"running": True, "pid": os.getpid(), "at": time.time(), "lastSuccess": snapshot,
                              "error": error, "deliveryError": delivery_error, "widget": payload}
                    write_status(folder, status)
                self.cancel.wait(.5)
        finally:
            self.cancel.set()
            if self.query:
                self.query.join(timeout=4)
            try:
                self.app.publish({"id": WIDGET_ID, "remove": True})
            except (OSError, ValueError, URLError):
                pass
            write_status(folder, {"running": False, "pid": os.getpid(), "at": time.time()})

    def read_agent_accounts(self):
        data_dir = self.app.plugin_dir.parent.parent
        accounts = read_accounts(data_dir)
        with self.lock:
            self.accounts = accounts
            self.revision += 1
            snapshot = self.snapshot
        try:
            notices = low_quota_notices(data_dir, snapshot, accounts) + update_usage_environment(data_dir)
            if notices:
                with self.lock:
                    self.notice = self.notice or "，".join(dict.fromkeys(notices))
                    self.revision += 1
        except (OSError, ValueError):
            pass


def ensure_app(app, executable=None):
    if app.health():
        return
    program = Path(executable).expanduser().resolve() if executable else HERE.parent.parent / "Ciallo.exe"
    if not program.is_file():
        raise RuntimeError("没有找到 Ciallo，请用 --app-exe 指定程序路径")
    subprocess.Popen([str(program)], cwd=program.parent,
                     creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    deadline = time.monotonic() + 20
    while time.monotonic() < deadline:
        if app.health():
            return
        time.sleep(.5)
    raise RuntimeError("Ciallo 尚未启动，请先打开程序")


def main():
    global STATUS_DIR
    parser = argparse.ArgumentParser(description="Ciallo Agent quota widget")
    parser.add_argument("--launch-app", action="store_true")
    parser.add_argument("--stop", action="store_true")
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--once", action="store_true")
    parser.add_argument("--port", type=int, default=int(os.environ.get("WAKUWAKU_PORT", "47213")))
    parser.add_argument("--timeout", type=int, default=20)
    parser.add_argument("--plugin-dir", type=Path, help="已安装 Agent 额度插件的目录")
    parser.add_argument("--app-exe", type=Path, help="--launch-app 启动的 Ciallo 程序")
    parser.add_argument("--state-dir", type=Path, help="读取器锁、控制和状态文件的目录")
    args = parser.parse_args()
    STATUS_DIR = args.state_dir.expanduser().resolve() if args.state_dir else HERE
    STATUS_DIR.mkdir(parents=True, exist_ok=True)
    if args.stop:
        command("stop", STATUS_DIR)
        return 0
    app = Ciallo(args.port, args.plugin_dir)
    if args.check or args.once:
        snapshot = {"at": time.time(), **read_limits(timeout=args.timeout)}
        if args.once:
            app.publish(make_widget(snapshot))
        snapshot.pop("identity", None)
        print(json.dumps(snapshot, ensure_ascii=True, indent=2))
        return 0
    if args.launch_app:
        ensure_app(app, args.app_exe)
    if not app.health():
        raise RuntimeError("请先启动 Ciallo")
    try:
        with Lease(STATUS_DIR):
            Worker(app, REFRESH_SECONDS, max(5, args.timeout), STATUS_DIR).run()
    except RuntimeError as error:
        if str(error) != "already_running":
            raise
        command("refresh", STATUS_DIR)
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError) as error:
        write_status(STATUS_DIR, {"running": False, "error": str(error)})
        raise
