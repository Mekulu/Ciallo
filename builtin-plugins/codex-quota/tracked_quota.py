"""Tracked quota providers and account status assembly."""
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timedelta
import json
import re
import struct
import time
from urllib.error import HTTPError
from urllib.parse import quote, unquote
from urllib.request import Request

from agent_accounts import antigravity_windows, claude_windows, numeric, opencode_windows, percentage, reading, timestamp, zcode_windows
from tracked_auth import WORKBUDDY, workbuddy_response
from reader_runtime import RetrySchedule, read_body, transient_network

MANUAL_PROVIDERS = {'claude', 'opencode', 'cursor', 'copilot', 'kimi', 'zcode', 'dsh', 'minimax',
                    'openrouter', 'factory', 'grok', 'kilo', 'moonshot', 'synthetic'}
_retry = RetrySchedule(60, 300)
_credential_stamps = {}
_recent_readings = {}


def named_reading(windows, name, plan):
    result = reading('tracked', windows, plan=plan)
    if result and name:
        result['account'] = {'label': name, 'plan': plan}
    return result


def get_json(urlopen, url, /, **headers):
    request = Request(url, headers={"Accept": "application/json"})
    for key, value in headers.items():
        request.add_unredirected_header(key.replace("_", "-"), value)
    with urlopen(request, timeout=7) as response:
        return json.loads(read_body(response, 512 * 1024))


def agy_quota(folder, credentials, *, google_token, request_json, save_credential):
    if time.time() + 60 >= credentials["expires_at"]:
        fields = {key: credentials[key] for key in ("client_id", "client_secret", "refresh_token")}
        credentials = google_token({**fields, "grant_type": "refresh_token"}, credentials)
        save_credential(folder, credentials)
    base = "https://cloudcode-pa.googleapis.com"
    def call(host, method, body):
        return request_json(f"{host}/v1internal:{method}", token=credentials["access_token"],
                            body=body, headers={"Content-Type": "application/json", "User-Agent": "antigravity/hub/2.23.1 windows/amd64"})
    info = call(base, "loadCodeAssist", {"metadata": {"ideType": "ANTIGRAVITY"}})
    context = info.get("response") or info
    project = context.get("cloudaicompanionProject") or context.get("projectId")
    if isinstance(project, dict):
        project = project.get("id") or project.get("value") or project.get("projectId")
    body = {"project": project} if isinstance(project, str) and project else {}
    plan = (context.get("paidTier") or context.get("currentTier") or {}).get("name") or ""
    for host in ("https://daily-cloudcode-pa.googleapis.com", base):
        try:
            windows = antigravity_windows(call(host, "retrieveUserQuotaSummary", body))
        except HTTPError as error:
            if error.code in (401, 429):
                raise
            continue
        if windows:
            return reading("tracked", windows, credentials["email"], plan)
    fallback = call(base, "retrieveUserQuota", body)
    pools = {}
    for bucket in fallback.get("buckets") or []:
        model = str(bucket.get("modelId") or "").lower()
        left = numeric(bucket.get("remainingFraction"))
        if not model or left is None:
            continue
        if "argon" in model:
            group = "Gemini 4 Argon"
        elif "gemini" in model and "pro" in model:
            group = "Gemini Pro"
        elif "gemini" in model and "flash" in model:
            group = "Gemini Flash"
        else:
            group = "Claude"
        candidate = percentage(group, 100 - left * 100, bucket.get("resetTime"))
        if group not in pools or candidate["remaining"] < pools[group]["remaining"]:
            pools[group] = candidate
    return reading("tracked", list(pools.values()), credentials["email"], plan)


def workbuddy_quota(folder, credentials, *, request_json, save_credential):
    origin, _, billing, domains = WORKBUDDY[credentials["realm"]]
    domain, uid, tenant = (credentials[key] for key in ("domain", "uid", "enterpriseId"))
    if domain not in domains:
        raise ValueError("invalid WorkBuddy domain")
    headers = {"Content-Type": "application/json", "X-Domain": domain, "X-User-Id": uid}
    if tenant:
        headers.update({"X-Enterprise-Id": tenant, "X-Tenant-Id": tenant})
    if credentials["expires_at"] <= time.time() + 60:
        updated = workbuddy_response(request_json(origin + "/v2/plugin/auth/token/refresh",
            token=credentials["accessToken"], body={}, headers={**headers,
                "X-Refresh-Token": credentials["refreshToken"], "X-Auth-Refresh-Source": "plugin"}))
        if any(key in updated and (updated[key] or "") != value for key, value in
               (("uid", uid), ("userId", uid), ("enterpriseId", tenant), ("domain", domain))) or not updated.get("accessToken"):
            raise PermissionError("WorkBuddy account changed")
        credentials = {**credentials, **updated,
                       "expires_at": timestamp(updated.get("expiresAt")) or time.time() + (numeric(updated.get("expiresIn")) or 3600)}
        save_credential(folder, credentials)
    suffix = "/billing/meter/get-enterprise-user-usage" if tenant else "/billing/meter/get-user-resource"
    now = datetime.now()
    body = {} if tenant else {"PageNumber": 1, "PageSize": 100, "ProductCode": "p_tcaca", "Status": [0, 3],
                              "PackageEndTimeRangeBegin": now.strftime("%Y-%m-%d %H:%M:%S"),
                              "PackageEndTimeRangeEnd": (now + timedelta(days=36865)).strftime("%Y-%m-%d %H:%M:%S")}
    version = "/v2" if credentials["realm"] == "cn" else ""
    try:
        payload = request_json(billing + version + suffix, token=credentials["accessToken"], headers=headers, body=body)
    except HTTPError as error:
        if version or error.code != 404:
            raise
        payload = request_json(billing + "/v2" + suffix, token=credentials["accessToken"], headers=headers, body=body)
    data = payload.get("data") or payload.get("Data") or payload
    data = data.get("data") or data
    if tenant:
        limit, used = numeric(data.get("limitNum")), numeric(data.get("credit", data.get("used")))
        if limit is None or used is None or limit < 0 or used < 0:
            return None
        remaining = max(0, limit - used)
        reset = timestamp(data.get("cycleResetTime"))
    else:
        package = (data.get("Response") or {}).get("Data") or data
        active = [row for row in package.get("Accounts", []) if numeric(row.get("Status", row.get("status"))) in (0, None)]
        values = [numeric(row.get("CycleCapacityRemainPrecise", row.get("cycleCapacityRemainPrecise"))) for row in active]
        if not values or any(value is None or value < 0 for value in values):
            return None
        remaining, reset = sum(values), None
    return reading("tracked", [{"key": "credits", "name": "Credits", "amount": remaining, "currency": "CREDITS",
                                "resetsAt": reset}], credentials["email"], "Enterprise" if tenant else "Personal")


def claude_web(credential, *, get_json):
    key = credential["secret"].removeprefix("sessionKey=")
    if not re.fullmatch(r"sk-ant-[^\s;]+", key):
        raise ValueError("invalid Claude session")
    base, headers = "https://claude.ai/api", {"Cookie": f"sessionKey={key}"}
    orgs = get_json(base + "/organizations", **headers)
    if isinstance(orgs, dict):
        orgs = orgs.get("organizations") or orgs.get("data") or []
    def org_id(org):
        return org.get("uuid") or org.get("id") or org.get("organization_uuid")
    chosen = credential.get("workspace")
    if not chosen and len(orgs) == 1:
        chosen = org_id(orgs[0])
    if not chosen or not any(chosen == org_id(org) for org in orgs):
        return {"status": "organization_required"}
    account = get_json(base + "/account", **headers)
    account = account.get("account") or account
    email = account.get("email_address") or account.get("email") or ""
    windows = claude_windows(get_json(base + f"/organizations/{quote(chosen, safe='')}/usage", **headers))
    return reading("tracked", windows, email)


def opencode_web(credential, *, get_json, request_json):
    if credential["method"] == "key":
        payload = request_json("https://opencode.ai/zen/go/v1/usage", token=credential["secret"])
        return reading("tracked", opencode_windows(payload), plan="Go")
    base, headers = "https://opencode.ai/console/api", {"Cookie": credential["secret"]}
    orgs = get_json(base + "/orgs", **headers)
    workspace = credential.get("workspace") or next((org.get("id") for org in orgs
        if re.fullmatch(r"(?:wrk_|org_)[A-Za-z0-9_-]+", org.get("id") or "")), "")
    if not re.fullmatch(r"(?:wrk_|org_)[A-Za-z0-9_-]+", workspace) or not any(org.get("id") == workspace for org in orgs):
        return {"status": "organization_required"}
    go = get_json(base + "/go/status", **headers, X_Org_Id=workspace)
    access = go.get("access") or {}
    meters, windows = access.get("meters") or {}, []
    for field, key in (("fiveHour", "5h"), ("week", "week"), ("month", "month")):
        meter = meters.get(field) or {}
        used, limit = numeric(meter.get("usedMicroCents")), numeric(meter.get("limitMicroCents"))
        if used is not None and limit is not None and limit > 0:
            windows.append(percentage(field, used / limit * 100, meter.get("resetsAt"), key=key))
    try:
        billing = get_json(base + "/billing/status", **headers, X_Org_Id=workspace)
        amount = numeric(billing.get("balanceMicroCents"))
        if billing.get("billingMode") == "prepaid" and billing.get("mode") == "pay-as-you-go" and amount is not None:
            windows.append({"key": "balance", "amount": amount / 100000000, "currency": "USD"})
    except (OSError, ValueError):
        pass
    return reading("tracked", windows, plan="Go")


def copilot_quota(credential, *, get_json):
    headers = {'Authorization': 'token ' + credential['secret'], 'Editor-Version': 'vscode/1.96.2',
               'Editor-Plugin-Version': 'copilot-chat/0.26.7', 'User-Agent': 'GitHubCopilotChat/0.26.7',
               'X-Github-Api-Version': '2025-04-01'}
    data = get_json('https://api.github.com/copilot_internal/user', **headers)
    windows = []
    for key, raw in (data.get('quota_snapshots') or data.get('quotaSnapshots') or {}).items():
        if not isinstance(raw, dict) or raw.get('unlimited') is True:
            continue
        remaining = numeric(raw.get('percent_remaining', raw.get('percentRemaining')))
        entitlement, count = numeric(raw.get('entitlement')), numeric(raw.get('remaining'))
        if remaining is None and entitlement and entitlement > 0 and count is not None:
            remaining = count / entitlement * 100
        if remaining is not None and not (entitlement == 0 and count == 0):
            windows.append(percentage(key.replace('_', ' ').title(), 100 - remaining,
                data.get('quota_reset_date'), key='copilot-' + key))
    identity = get_json('https://api.github.com/user', **headers)
    return named_reading(windows, identity.get('login') or '', data.get('copilot_plan') or 'Copilot')


def cursor_quota(credential, *, get_json, request_json):
    raw = credential['secret'].removeprefix('WorkosCursorSessionToken=')
    headers = {'Cookie': 'WorkosCursorSessionToken=' + raw, 'User-Agent': 'Mozilla/5.0', 'Referer': 'https://cursor.com/dashboard'}
    data = get_json('https://cursor.com/api/usage-summary', **headers)
    user = get_json('https://cursor.com/api/auth/me', **headers)
    windows = []
    individual = data.get('individualUsage') or {}
    plan = individual.get('plan') or {}
    used = numeric(plan.get('totalPercentUsed'))
    limit, amount = numeric(plan.get('limit')), numeric(plan.get('used'))
    if used is None and limit and limit > 0 and amount is not None:
        used = amount / limit * 100
    reset, plan_key = data.get('billingCycleEnd'), 'month'
    try:
        info = request_json('https://cursor.com/api/dashboard/get-plan-info', headers={**headers, 'Content-Type': 'application/json'}, body={})
    except (OSError, ValueError):
        info = {}
    if info.get('isMerged') is True:
        plan_info = info.get('planInfo') or {}
        used = used if plan_info.get('includedUsagePeriod') == 'INCLUDED_USAGE_PERIOD_MONTHLY' else None
        plan_key = 'week' if plan_info.get('includedUsagePeriod') == 'INCLUDED_USAGE_PERIOD_WEEKLY' else 'month'
        reset = plan_info.get('includedUsageResetsAt') or reset
        token = unquote(raw).partition('::')[2]
        if token.count('.') == 2:
            current = request_json('https://api2.cursor.sh/aiserver.v1.DashboardService/GetCurrentPeriodUsage', token=token,
                headers={'Content-Type': 'application/json', 'Connect-Protocol-Version': '1'}, body={})
            actual = numeric((current.get('planUsage') or {}).get('totalPercentUsed'))
            if actual is not None:
                used = actual
    if used is not None:
        windows.append(percentage('Plan', used, reset, key=plan_key))
    for name, block in [('On demand', individual.get('onDemand')), ('Team pool', (data.get('teamUsage') or {}).get('pooled'))]:
        if not isinstance(block, dict):
            continue
        limit, used = numeric(block.get('limit')), numeric(block.get('used'))
        if limit is not None and used is not None and limit > 0:
            windows.append(percentage(name, used / limit * 100, data.get('billingCycleEnd'), key=name.lower().replace(' ', '-')))
    return reading('tracked', windows, user.get('email') or '', data.get('membershipType') or '')


def detail_percent(detail):
    if not isinstance(detail, dict):
        return None
    pick = lambda *keys: next((value for key in keys if (value := numeric(detail.get(key))) is not None), None)
    used, limit, remaining = pick('used', 'usedValue', 'used_value', 'usage'), pick('limit', 'total', 'max', 'capacity'), pick('remaining', 'remainingValue', 'remaining_value')
    if limit and limit > 0 and (used is not None or remaining is not None):
        return (used if used is not None else limit - remaining) / limit * 100
    return pick('percent', 'percentage', 'usedPercent', 'used_percent', 'usagePercentage', 'usage_percentage')


def kimi_windows(body):
    body = body.get('data') or body
    windows = []
    main = body.get('usage')
    if (used := detail_percent(main)) is not None:
        windows.append(percentage(main.get('name') or 'Weekly', used, main.get('resetAt') or main.get('reset_at') or main.get('resetTime'), key='week'))
    for entry in body.get('limits') or []:
        detail = entry.get('detail') or entry.get('usage') or entry
        used = detail_percent(detail)
        if used is None:
            continue
        window = entry.get('window') or entry.get('period') or {}
        duration = numeric(window.get('duration', window.get('value')))
        unit = str(window.get('timeUnit') or window.get('unit') or '').lower()
        minutes = duration * {'hour': 60, 'hours': 60, 'minute': 1, 'minutes': 1, 'day': 1440, 'days': 1440}.get(unit, 0) if duration else None
        key = '5h' if minutes == 300 else 'week' if minutes == 10080 else 'kimi-' + str(len(windows))
        if not any(w['key'] == key for w in windows):
            windows.append(percentage(detail.get('name') or 'Limit', used, detail.get('resetTime') or detail.get('resetAt') or detail.get('reset_at'), minutes, key))
    return windows


def kimi_quota(credential, *, request_json):
    data = request_json('https://api.kimi.com/coding/v1/usages', token=credential['secret'])
    return reading('tracked', kimi_windows(data), plan='Kimi Code')


def deepseek_quota(credential, *, request_json):
    data = request_json('https://api.deepseek.com/user/balance', token=credential['secret'])
    rows = [r for r in data.get('balance_infos') or [] if numeric(r.get('total_balance')) is not None and r.get('currency')]
    rows.sort(key=lambda r: (-(numeric(r['total_balance']) or 0), r['currency'] != 'USD'))
    windows = [{'key': 'balance', 'name': 'Balance', 'amount': numeric(rows[0]['total_balance']), 'currency': rows[0]['currency']}] if rows else []
    return reading('tracked', windows, plan='API')


def balance_reading(amount, currency, plan):
    amount = numeric(amount)
    if amount is None:
        return None
    return reading('tracked', [{'key': 'balance', 'name': 'Balance', 'amount': amount, 'currency': currency}], plan=plan)


def kilo_quota(credential, *, request_json):
    # Kilo's profile endpoint already converts the personal balance to dollars.
    data = request_json('https://api.kilo.ai/api/profile/balance', token=credential['secret'])
    return balance_reading(data.get('balance'), 'USD', 'Kilo Code')


def moonshot_quota(credential, *, request_json):
    # The two platforms issue independent keys. Never retry on the other host.
    base, currency = {'cn': ('https://api.moonshot.cn', 'CNY'),
                      'ai': ('https://api.moonshot.ai', 'USD')}[credential.get('realm', 'cn')]
    data = request_json(base + '/v1/users/me/balance', token=credential['secret'])
    if numeric(data.get('code')) != 0:
        return None
    return balance_reading((data.get('data') or {}).get('available_balance'), currency, 'API')


def synthetic_quota(credential, *, request_json):
    data = request_json('https://api.synthetic.new/v2/quotas', token=credential['secret'])
    subscription = data.get('subscription') or {}
    limit, requests = numeric(subscription.get('limit')), numeric(subscription.get('requests'))
    if limit is None or limit <= 0 or requests is None or requests < 0:
        return None
    window = percentage('Subscription', requests / limit * 100, subscription.get('renewsAt'), key='subscription')
    return reading('tracked', [window], plan='Synthetic')


def glm_quota(credential, *, request_json):
    base = 'https://api.z.ai' if credential.get('realm') == 'ai' else 'https://open.bigmodel.cn'
    data = request_json(base + '/api/monitor/usage/quota/limit', token=credential['secret'])
    return reading('tracked', zcode_windows(data, 'coding-plan'), plan='Coding Plan')


def minimax_quota(credential, *, request_json):
    base = 'https://api.minimax.io' if credential.get('realm') == 'ai' else 'https://api.minimaxi.com'
    data = request_json(base + '/v1/api/openplatform/coding_plan/remains', token=credential['secret'])
    rows = (data.get('data') or data).get('model_remains') or []
    general = next((row for row in rows if row.get('model_name') == 'general'), {})
    windows = []
    for prefix, key, name, reset, minutes in [('current_interval', '5h', '5h', 'end_time', 300), ('current_weekly', 'week', 'Weekly', 'weekly_end_time', 10080)]:
        remaining = numeric(general.get(prefix + '_remaining_percent'))
        if remaining is not None and not (numeric(general.get(prefix + '_status')) == 3 and remaining >= 100):
            windows.append(percentage(name, 100 - remaining, general.get(reset), minutes, key))
    return reading('tracked', windows, plan='Coding Plan')


def openrouter_quota(credential, *, request_json):
    key = request_json('https://openrouter.ai/api/v1/key', token=credential['secret']).get('data') or {}
    windows = []
    limit, used = numeric(key.get('limit')), numeric(key.get('usage'))
    if limit is not None and limit > 0 and used is not None:
        windows.append(percentage('API key limit', used / limit * 100, key='key-limit'))
    try:
        credits = request_json('https://openrouter.ai/api/v1/credits', token=credential['secret']).get('data') or {}
        total, used = numeric(credits.get('total_credits')), numeric(credits.get('total_usage'))
        if total is not None and used is not None:
            windows.append({'key': 'balance', 'name': 'Credits', 'amount': max(0, total - used), 'currency': 'USD'})
    except HTTPError as error:
        if not windows or error.code not in (401, 403):
            raise
    return named_reading(windows, key.get('label') or '', 'Free' if key.get('is_free_tier') else 'API')


def factory_quota(credential, *, request_json):
    auth = request_json('https://api.factory.ai/api/app/auth/me', token=credential['secret'])
    data = request_json('https://api.factory.ai/api/billing/limits', token=credential['secret'])
    windows = []
    if data.get('usesTokenRateLimitsBilling') is True:
        for pool_name, pool in (data.get('limits') or {}).items():
            if not isinstance(pool, dict):
                continue
            for field, key, name, minutes in [('fiveHour','5h','5h',300), ('weekly','week','Weekly',10080), ('monthly','month','Monthly',None)]:
                bucket = pool.get(field) or {}
                used = numeric(bucket.get('usedPercent'))
                if used is not None:
                    reset = time.time() + numeric(bucket['secondsRemaining']) if numeric(bucket.get('secondsRemaining')) is not None else bucket.get('windowEnd')
                    windows.append(percentage(name if pool_name == 'standard' else pool_name + ' ' + name, used, reset, minutes, key if pool_name == 'standard' else pool_name + '-' + key))
    user = auth.get('userProfile') or auth.get('user') or auth
    user = user.get('workosUser') or user
    return reading('tracked', windows, user.get('email') or '', 'Factory')


def grok_windows(data, now=None):
    now = time.time() if now is None else now
    floats, times = [], []
    def scan(payload, path=()):
        if len(path) > 8:
            return
        offset = 0
        def varint():
            nonlocal offset
            result = shift = 0
            while offset < len(payload) and shift <= 63:
                value = payload[offset]; offset += 1
                result |= (value & 127) << shift
                if not value & 128:
                    return result
                shift += 7
            raise ValueError('invalid billing response')
        while offset < len(payload):
            tag = varint(); field, wire = tag >> 3, tag & 7
            if not field:
                return
            where = path + (field,)
            if wire == 0:
                value = varint()
                if 1700000000 <= value <= 2100000000:
                    times.append((where, value))
            elif wire == 1:
                offset += 8
            elif wire == 2:
                length = varint(); end = offset + length
                if end > len(payload):
                    return
                try:
                    scan(payload[offset:end], where)
                except (ValueError, struct.error):
                    pass
                offset = end
            elif wire == 5 and offset + 4 <= len(payload):
                value = struct.unpack_from('<f', payload, offset)[0]; offset += 4
                if field == 1 and 0 <= value <= 100:
                    floats.append((where, value))
            else:
                return
    offset = 0
    while offset + 5 <= len(data):
        flag, length = data[offset], int.from_bytes(data[offset + 1:offset + 5], 'big')
        payload = data[offset + 5:offset + 5 + length]; offset += 5 + length
        if len(payload) != length:
            raise ValueError('incomplete billing response')
        if flag & 128:
            if re.search(br'grpc-status:\s*(?:7|16)(?:\r?\n|$)', payload):
                raise PermissionError('authorization expired')
        else:
            scan(payload)
    if not floats:
        return []
    percent = min(floats, key=lambda row: len(row[0]))[1]
    resets = [value for path, value in times if value > now]
    reset = next((value for path, value in times if path == (1, 5, 1) and value > now), min(resets) if resets else None)
    start = next((value for path, value in times if path == (1, 4, 1)), None)
    minutes = (reset - start) / 60 if reset and start and reset > start else None
    return [percentage('Subscription', percent, reset, minutes,
        '5h' if minutes == 300 else 'week' if minutes == 10080 else 'grok')]


def grok_quota(credential, *, urlopen):
    request = Request('https://grok.com/grok_api_v2.GrokBuildBilling/GetGrokCreditsConfig',
        data=b'\0\0\0\0\0', headers={'X-XAI-Token-Auth': 'xai-grok-cli', 'Content-Type': 'application/grpc-web+proto',
        'X-Grpc-Web': '1', 'Origin': 'https://grok.com', 'Referer': 'https://grok.com/?_s=usage',
        'User-Agent': 'Grok Build', 'X-User-Agent': 'connect-es/2.1.1'})
    request.add_unredirected_header('Authorization', 'Bearer ' + credential['secret'])
    with urlopen(request, timeout=7) as response:
        if response.headers.get('grpc-status') in ('7', '16'):
            raise PermissionError('authorization expired')
        return reading('tracked', grok_windows(read_body(response, 512 * 1024)), plan='SuperGrok')


def read_all(data, *, FETCHERS, load_credential, read_json):
    root = data / "tracked-accounts"
    def read_one(folder):
        if not folder.is_dir() or not folder.name.isdecimal() or (folder / "disabled").exists():
            return None
        metadata = read_json(folder / "metadata.json")
        provider = metadata.get("provider")
        if not (folder / "credential.dat").is_file():
            return None
        row = {"id": folder.name, "provider": provider, "status": "unavailable"}
        stamp = None
        try:
            auth = read_json(folder / 'authorization.json')
            if (folder / 'pending').exists() and (time.time() - (folder / 'pending').stat().st_mtime < 190 or
                                                  time.time() < (numeric(auth.get('expiresAt')) or 0) + 30):
                return None
            stamp = (folder / 'credential.dat').stat().st_mtime_ns
            if _credential_stamps.get(folder) != stamp:
                _credential_stamps[folder] = stamp
                _retry.reset(folder)
            fetch = FETCHERS.get(provider)
            if not fetch:
                return None
            if _retry.ready(folder):
                credential = load_credential(folder)
                # Older saved credentials have no binding. New manual secrets must
                # never be sent to a different service after metadata changes.
                if credential.get('_tracked_provider', provider) != provider:
                    raise PermissionError('account provider mismatch')
                result = fetch(folder, credential) if provider in ('agy', 'workbuddy') else fetch(credential)
                _retry.reset(folder)
                if result:
                    row.update(result)
        except PermissionError:
            row["status"] = "authentication"
        except HTTPError as error:
            if error.code in (401, 403):
                row["status"] = "authentication"
            elif transient_network(error):
                _retry.fail(folder)
            error.close()
        except OSError as error:
            if transient_network(error):
                _retry.fail(folder)
        except (ValueError, TypeError, KeyError, AttributeError):
            pass
        if provider in MANUAL_PROVIDERS and stamp is not None:
            try:
                if (folder / 'credential.dat').stat().st_mtime_ns != stamp:
                    return None
            except OSError:
                return None
        if (folder / "disabled").exists():
            _recent_readings.pop(folder, None)
            return None
        if row["status"] == "live":
            try:
                current_stamp = (folder / "credential.dat").stat().st_mtime_ns
            except OSError:
                return None
            _recent_readings[folder] = (current_stamp, row.copy())
        elif row["status"] == "authentication":
            _recent_readings.pop(folder, None)
        elif row["status"] == "unavailable":
            old = _recent_readings.get(folder)
            if old is not None and old[0] == stamp:
                row = dict(old[1], status="cached")
        return row
    folders = sorted(root.iterdir()) if root.is_dir() else []
    for old in list(_credential_stamps):
        if old.parent == root and (old not in folders or not (old / "credential.dat").is_file()):
            del _credential_stamps[old]
            _recent_readings.pop(old, None)
            _retry.reset(old)
    with ThreadPoolExecutor(max_workers=6) as pool:
        return [row for row in pool.map(read_one, folders) if row]
