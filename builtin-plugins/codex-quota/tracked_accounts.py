"""CLI and compatibility exports for separately authorized account readers."""
import json
import os
from pathlib import Path
import sys
import tempfile
import time
import tomllib
from urllib.error import HTTPError
from urllib.request import urlopen
import webbrowser
from reader_runtime import watch_parent

from agent_accounts import antigravity_windows, claude_windows, configure_network, numeric, opencode_windows, percentage, read_json, reading, request_json, timestamp, zcode_windows
import tracked_auth as _auth
import tracked_quota as _quota
from tracked_auth import GOOGLE_SCOPES, GOOGLE_TOKEN, WORKBUDDY
from tracked_quota import MANUAL_PROVIDERS
from tracked_quota import named_reading, detail_percent, kimi_windows, grok_windows
from tracked_auth import authorization, AuthorizationError, workbuddy_response
from tracked_store import Blob, protect, save_credential, load_credential
from codex_client import jwt_claims, login_codex, oauth_credentials, QuotaError


# Pass collaborators at the call boundary so existing imports and patches use the same entry points.
def auth_step(folder, stage, operation):
    return _auth.auth_step(folder, stage, operation, read_json=read_json)


def form_json(url, fields):
    return _auth.form_json(url, fields, urlopen=urlopen)


def google_token(fields, previous=None):
    return _auth.google_token(fields, previous, urlopen=urlopen)


def agy_login(folder):
    return _auth.agy_login(folder, auth_step=auth_step, authorization=authorization, google_token=google_token, request_json=request_json)


def workbuddy_login(folder, realm):
    return _auth.workbuddy_login(folder, realm, authorization=authorization, request_json=request_json)


def copilot_login(folder):
    return _auth.copilot_login(folder, authorization=authorization, form_json=form_json)


def agy_quota(folder, credentials):
    return _quota.agy_quota(folder, credentials, google_token=google_token, request_json=request_json, save_credential=save_credential)


def workbuddy_quota(folder, credentials):
    return _quota.workbuddy_quota(folder, credentials, request_json=request_json, save_credential=save_credential)


def claude_web(credential):
    return _quota.claude_web(credential, get_json=get_json)


def opencode_web(credential):
    return _quota.opencode_web(credential, get_json=get_json, request_json=request_json)


def copilot_quota(credential):
    return _quota.copilot_quota(credential, get_json=get_json)


def cursor_quota(credential):
    return _quota.cursor_quota(credential, get_json=get_json, request_json=request_json)


def kimi_quota(credential):
    return _quota.kimi_quota(credential, request_json=request_json)


def deepseek_quota(credential):
    return _quota.deepseek_quota(credential, request_json=request_json)


def kilo_quota(credential):
    return _quota.kilo_quota(credential, request_json=request_json)


def moonshot_quota(credential):
    return _quota.moonshot_quota(credential, request_json=request_json)


def synthetic_quota(credential):
    return _quota.synthetic_quota(credential, request_json=request_json)


def glm_quota(credential):
    return _quota.glm_quota(credential, request_json=request_json)


def minimax_quota(credential):
    return _quota.minimax_quota(credential, request_json=request_json)


def openrouter_quota(credential):
    return _quota.openrouter_quota(credential, request_json=request_json)


def factory_quota(credential):
    return _quota.factory_quota(credential, request_json=request_json)


def grok_quota(credential):
    return _quota.grok_quota(credential, urlopen=urlopen)


def read_all(data):
    return _quota.read_all(data, FETCHERS=FETCHERS, load_credential=load_credential, read_json=read_json)


def get_json(url, **headers):
    return _quota.get_json(urlopen, url, **headers)


FETCHERS = {'agy': agy_quota, 'workbuddy': workbuddy_quota, 'claude': claude_web, 'opencode': opencode_web,
            'cursor': cursor_quota, 'copilot': copilot_quota, 'kimi': kimi_quota, 'dsh': deepseek_quota,
            'kilo': kilo_quota, 'moonshot': moonshot_quota, 'synthetic': synthetic_quota,
            'zcode': glm_quota, 'minimax': minimax_quota, 'openrouter': openrouter_quota, 'factory': factory_quota, 'grok': grok_quota}


def run(folder):
    metadata = read_json(folder / "metadata.json")
    provider = metadata.get("provider")
    if provider == "codex":
        try:
            return login_codex(folder, metadata.get("method"), authorization)
        except QuotaError as error:
            message = {
                "not_found": "未找到 Codex CLI，请安装或更新 Codex 后重试",
                "timeout": "Codex 登录超时，请重试或改用另一种验证方式",
                "network": "无法连接 Codex，请检查网络或代理后重试",
                "authentication": "登录未完成，请在浏览器确认授权后返回",
                "invalid_login": "未收到有效登录链接，请更新 Codex 后重试",
            }.get(error.code, "无法启动验证，请更新 Codex 或改用另一种验证方式")
            raise AuthorizationError(message) from None
    configure_network(folder.parent.parent)
    if provider == "agy":
        credential = agy_login(folder)
    elif provider == "workbuddy":
        credential = workbuddy_login(folder, metadata.get("realm", "cn"))
    elif provider == 'copilot' and metadata.get('method') != 'token':
        credential = copilot_login(folder)
    else:
        if provider not in MANUAL_PROVIDERS:
            raise ValueError('unsupported provider')
        credential = json.load(sys.stdin)
        if not isinstance(credential.get("secret"), str) or not credential["secret"] or any(c in credential["secret"] for c in "\r\n\0"):
            raise ValueError("credential is invalid")
        credential['realm'] = metadata.get('realm', 'cn')
        credential['_tracked_provider'] = provider
    save_credential(folder, credential)


def replace_auth(target, body):
    with tempfile.NamedTemporaryFile(dir=target.parent, delete=False) as temp:
        path = Path(temp.name)
        temp.write(body)
    try:
        os.replace(path, target)
    finally:
        path.unlink(missing_ok=True)


def switch_codex(folder, local):
    if any((folder / file).exists() for file in ("disabled", "pending", "error.json")):
        raise ValueError("该账号尚未完成授权")
    credentials = oauth_credentials(folder)
    if not credentials or not (credentials[1] or credentials[2]):
        raise ValueError("账号授权不可用，请重新授权")
    expires = numeric(jwt_claims(credentials[0]).get("exp"))
    if expires is not None and expires <= time.time():
        raise ValueError("此账号登录已过期，请刷新额度或重新授权")
    local.mkdir(parents=True, exist_ok=True)
    config = local / "config.toml"
    if config.is_file():
        with config.open("rb") as stream:
            store = tomllib.load(stream).get("cli_auth_credentials_store")
        if store == "keyring":
            raise ValueError("Codex 当前使用系统凭据库，文件账号无法切换")
    target = local / "auth.json"
    body = (folder / "auth.json").read_bytes()
    previous = oauth_credentials(local)
    if previous and previous[1:3] == credentials[1:3]:
        return
    if target.is_file():
        old = target.read_bytes()
        if previous:
            match = next((item for item in folder.parent.iterdir()
                          if item.is_dir() and not (item / "disabled").exists()
                          and not (item / "pending").exists()
                          and (oauth_credentials(item) or ())[1:3] == previous[1:3]), None)
            if match is None:
                match = folder.parent / str(time.time_ns())
                match.mkdir()
            replace_auth(match / "auth.json", old)
        else:
            backup = local / f"auth.wakuwaku-{time.time_ns()}.json"
            replace_auth(backup, old)
    if (any((folder / file).exists() for file in ("disabled", "pending", "error.json"))
            or oauth_credentials(folder) != credentials):
        raise ValueError("账号状态已变更，请刷新后重试")
    replace_auth(target, body)


if __name__ == "__main__":
    if sys.argv[1:2] == ["--switch-codex"]:
        try:
            switch_codex(Path(sys.argv[2]), Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex"))
        except (OSError, ValueError) as error:
            print(str(error) if isinstance(error, ValueError) else "无法更新 Codex 本机登录文件")
            sys.exit(1)
        sys.exit(0)
    folder = Path(sys.argv[1])
    def parent_exited():
        try:
            (folder / "pending").unlink(missing_ok=True)
        finally:
            os._exit(1)
    watch_parent(os.getppid(), parent_exited)
    try:
        run(folder)
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
        # Never publish raw HTTP errors or response bodies containing credentials.
        message = (str(error) if isinstance(error, AuthorizationError)
                   else '授权已过期，请重新授权' if isinstance(error, HTTPError) and error.code in (401, 403)
                   else '请求过于频繁，请稍后重试' if isinstance(error, HTTPError) and error.code == 429
                   else '网络连接失败，请检查网络后重试' if isinstance(error, OSError)
                   else '授权未完成，请重试并在浏览器中完成登录')
        (folder / 'error.json').write_text(json.dumps({'error': message}), encoding='utf-8')
        sys.exit(1)
    finally:
        (folder / "pending").unlink(missing_ok=True)
