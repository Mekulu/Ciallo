"""Provider authorization and token exchange."""
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
import secrets
import time
from urllib.error import HTTPError
from urllib.parse import parse_qs, quote, urlencode, urlsplit
from urllib.request import Request
import webbrowser

from agent_accounts import numeric, timestamp
from reader_runtime import Backoff, read_body, transient_network

GOOGLE_TOKEN = "https://oauth2.googleapis.com/token"
GOOGLE_SCOPES = ("cloud-platform", "userinfo.email", "userinfo.profile", "cclog", "experimentsandconfigs")
WORKBUDDY = {
    "cn": ("https://www.codebuddy.cn", "workbuddy", "https://copilot.tencent.com",
           {"www.codebuddy.cn", "codebuddy.cn", "www.workbuddy.cn", "workbuddy.cn", "copilot.tencent.com"}),
    "ai": ("https://www.workbuddy.ai", "workbuddy-ai", "https://www.workbuddy.ai",
           {"www.workbuddy.ai", "workbuddy.ai"}),
}

# Protocols follow Token Monitor v0.89.0, src/shared/providers (MIT).
# These are quota/account providers, not a list of local session log readers.


def authorization(folder, url, user_code=None, lifetime=180):
    path = folder / 'authorization.json'
    temp = path.with_suffix('.tmp')
    if (folder / 'disabled').exists():
        raise AuthorizationError('已取消授权')
    state = {'authUrl': url, 'userCode': user_code, 'expiresAt': time.time() + lifetime, 'stage': 'browser'}
    temp.write_text(json.dumps(state), encoding='utf-8')
    os.replace(temp, path)
    # The persisted URL remains usable even if the default browser cannot open.
    try:
        opened = os.startfile(url) is None if os.name == 'nt' else webbrowser.open(url)
    except OSError:
        opened = False
    if not opened and not (folder / 'disabled').exists():
        temp.write_text(json.dumps(dict(state, opened=False)), encoding='utf-8')
        os.replace(temp, path)


class AuthorizationError(ValueError):
    pass


def auth_step(folder, stage, operation, *, read_json):
    state = read_json(folder / 'authorization.json')
    state['stage'] = stage
    temp = folder / 'authorization.tmp'
    temp.write_text(json.dumps(state), encoding='utf-8')
    os.replace(temp, folder / 'authorization.json')
    name = {'token': '交换授权令牌', 'profile': '读取 Google 账号'}[stage]
    try:
        return operation()
    except HTTPError as error:
        if error.code in (400, 401, 403):
            raise AuthorizationError(f'{name}被拒绝（HTTP {error.code}），请重新授权') from None
        raise AuthorizationError(f'{name}服务暂不可用（HTTP {error.code}），请稍后重试') from None
    except OSError:
        raise AuthorizationError(f'{name}时网络连接失败，请检查软件的网络代理后重试') from None


def form_json(url, fields, *, urlopen):
    request = Request(url, data=urlencode(fields).encode(),
        headers={'Content-Type': 'application/x-www-form-urlencoded', 'Accept': 'application/json'})
    with urlopen(request, timeout=10) as response:
        return json.loads(read_body(response, 128 * 1024))


def google_token(fields, previous=None, *, urlopen):
    request = Request(GOOGLE_TOKEN, data=urlencode(fields).encode(),
                      headers={"Content-Type": "application/x-www-form-urlencoded"})
    with urlopen(request, timeout=10) as response:
        result = json.loads(read_body(response, 128 * 1024))
    if not result.get("access_token") or not (result.get("refresh_token") or (previous or {}).get("refresh_token")):
        raise ValueError("Google authorization did not return credentials")
    if not result.get("refresh_token"):
        result.pop("refresh_token", None)
    result["expires_at"] = time.time() + (numeric(result.get("expires_in")) or 3600)
    return {**(previous or {}), **result}


def agy_login(folder, *, auth_step, authorization, google_token, request_json):
    client = os.environ.get("ANTIGRAVITY_OAUTH_CLIENT_ID")
    secret = os.environ.get("ANTIGRAVITY_OAUTH_CLIENT_SECRET")
    if not client or not secret:
        raise ValueError("请先配置 ANTIGRAVITY_OAUTH_CLIENT_ID 和 ANTIGRAVITY_OAUTH_CLIENT_SECRET")
    state, verifier = secrets.token_urlsafe(32), secrets.token_urlsafe(48)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")
    callback = {}

    class Handler(BaseHTTPRequestHandler):
        timeout = 2

        def log_message(self, *_):
            pass

        def do_GET(self):
            url = urlsplit(self.path)
            params = parse_qs(url.query)
            if url.path != "/oauth-callback" or not secrets.compare_digest(params.get("state", [""])[0], state):
                self.send_error(404)
                return
            callback["code"] = params.get("code", [""])[0]
            callback["denied"] = bool(params.get("error"))
            self.send_response(200)
            self.send_header("Content-Type", "text/plain; charset=utf-8")
            self.end_headers()
            self.wfile.write("群岛已收到浏览器回调，请回到软件查看授权结果。".encode())

    with HTTPServer(("127.0.0.1", 0), Handler) as server:
        server.timeout = 1
        redirect = f"http://127.0.0.1:{server.server_port}/oauth-callback"
        params = {"client_id": client, "redirect_uri": redirect, "response_type": "code",
                  "scope": " ".join(f"https://www.googleapis.com/auth/{scope}" for scope in GOOGLE_SCOPES),
                  "access_type": "offline", "prompt": "select_account consent", "state": state,
                  "code_challenge": challenge, "code_challenge_method": "S256"}
        authorization(folder, "https://accounts.google.com/o/oauth2/v2/auth?" + urlencode(params), lifetime=600)
        deadline = time.monotonic() + 600
        while not callback and time.monotonic() < deadline and not (folder / "disabled").exists():
            server.handle_request()
    if callback.get('denied'):
        raise AuthorizationError('浏览器未同意授权，请重新授权')
    if not callback.get("code"):
        raise AuthorizationError('等待浏览器授权超时，请重新授权')
    credentials = auth_step(folder, 'token', lambda: google_token({"client_id": client, "client_secret": secret, "code": callback["code"],
                                "code_verifier": verifier, "grant_type": "authorization_code", "redirect_uri": redirect}))
    profile = auth_step(folder, 'profile', lambda: request_json("https://www.googleapis.com/oauth2/v2/userinfo", token=credentials["access_token"]))
    email = profile.get("email")
    if not isinstance(email, str) or "@" not in email:
        raise ValueError("Google account unavailable")
    return {**credentials, "email": email, "client_id": client, "client_secret": secret}


def workbuddy_response(payload):
    if payload.get("code") not in (0, 200) or not isinstance(payload.get("data"), dict):
        if payload.get("code") in (401, 403, 12153):
            raise PermissionError("WorkBuddy authorization expired")
        raise ValueError("WorkBuddy response unavailable")
    return payload["data"]


def workbuddy_login(folder, realm, *, authorization, request_json):
    origin, platform, _, domains = WORKBUDDY[realm]
    initial = workbuddy_response(request_json(f"{origin}/v2/plugin/auth/state?platform={platform}", body={},
                                             headers={"Content-Type": "application/json"}))
    state, auth_url = initial["state"], initial["authUrl"]
    url = urlsplit(auth_url)
    params = parse_qs(url.query)
    if (url.scheme, url.netloc, url.path, url.fragment) != ("https", urlsplit(origin).netloc, "/login", "") \
            or params.get("state") != [state] or params.get("platform") != [platform]:
        raise ValueError("invalid WorkBuddy sign-in URL")
    authorization(folder, auth_url)
    deadline = time.monotonic() + 120
    def poll(path, waiting, **kwargs):
        retry = Backoff(1, 15)
        while time.monotonic() < deadline and not (folder / "disabled").exists():
            try:
                reply = request_json(f"{origin}/v2/plugin/{path}?state={quote(state, safe='')}", **kwargs)
            except OSError as error:
                if isinstance(error, HTTPError):
                    error.close()
                if not transient_network(error):
                    raise
                time.sleep(min(retry.fail(), max(0, deadline - time.monotonic())))
                continue
            retry.reset()
            if reply.get("code") != waiting:
                return workbuddy_response(reply)
            time.sleep(1)
        raise ValueError("authorization not completed")
    credential = poll("auth/token", 11217)
    domain = credential.get("domain") or urlsplit(origin).hostname
    if domain not in domains or not credential.get("accessToken") or not credential.get("refreshToken"):
        raise ValueError("invalid WorkBuddy credential")
    identity = poll("login/account", 12151, token=credential["accessToken"], headers={
        "X-Domain": domain, "X-No-User-Id": "true", "X-No-Enterprise-Id": "true", "X-No-Department-Info": "true"})
    uid, tenant = identity.get("uid"), identity.get("enterpriseId") or ""
    if not isinstance(uid, str) or not uid or identity.get("domain", domain) != domain \
            or any(field in credential and (credential[field] or "") != value
                   for field, value in (("uid", uid), ("userId", uid), ("enterpriseId", tenant))):
        raise ValueError("WorkBuddy account mismatch")
    return {**credential, "domain": domain, "uid": uid, "enterpriseId": tenant,
            "email": str(identity.get("email") or ""), "realm": realm,
            "expires_at": timestamp(credential.get("expiresAt")) or time.time() + (numeric(credential.get("expiresIn")) or 3600)}


def copilot_login(folder, *, authorization, form_json):
    client = 'Iv1.b507a08c87ecfe98'
    info = form_json('https://github.com/login/device/code', {'client_id': client, 'scope': 'read:user'})
    url = info.get('verification_uri_complete') or info.get('verification_uri') or ''
    if urlsplit(url).hostname != 'github.com' or not info.get('device_code') or not info.get('user_code'):
        raise ValueError('GitHub authorization unavailable')
    authorization(folder, url, info['user_code'])
    interval = max(1, numeric(info.get('interval')) or 5)
    retry = Backoff(interval, 30)
    delay = interval
    until = time.monotonic() + min(175, numeric(info.get('expires_in')) or 175)
    while time.monotonic() < until and not (folder / 'disabled').exists():
        time.sleep(min(delay, max(0, until - time.monotonic())))
        if time.monotonic() >= until or (folder / 'disabled').exists():
            break
        try:
            result = form_json('https://github.com/login/oauth/access_token', {
                'client_id': client, 'device_code': info['device_code'],
                'grant_type': 'urn:ietf:params:oauth:grant-type:device_code'})
        except OSError as error:
            if isinstance(error, HTTPError):
                error.close()
            if not transient_network(error):
                raise
            delay = max(interval, retry.fail())
            continue
        retry.reset()
        if result.get('access_token'):
            return {'secret': result['access_token'], 'method': 'token'}
        if result.get('error') == 'slow_down':
            interval += 5
        elif result.get('error') != 'authorization_pending':
            raise ValueError('GitHub authorization not completed')
        delay = interval
    raise ValueError('authorization not completed')
