"""Offline contract tests for accounts added through the clipboard."""
import io
import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import HTTPError
from urllib.request import HTTPRedirectHandler

import tracked_accounts as accounts


class ProviderTests(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.data = Path(temp.name)
        self.folder = self.data / "tracked-accounts" / "42"
        self.folder.mkdir(parents=True)

    def register(self, provider, method="key", realm="cn"):
        metadata = {"provider": provider, "realm": realm, "method": method}
        (self.folder / "metadata.json").write_text(json.dumps(metadata))
        payload = io.StringIO(json.dumps({"secret": "dummy-secret", "method": method}))
        with patch.object(accounts, "configure_network"), patch("sys.stdin", payload), \
                patch.object(accounts, "save_credential") as save:
            try:
                accounts.run(self.folder)
            except ValueError as exc:
                self.fail(f"{provider} registration rejected: {exc}")
        self.credential = save.call_args.args[1]
        (self.folder / "credential.dat").touch()

    def query(self, response, endpoint=None):
        def request(url, *, token):
            self.assertEqual(url, endpoint)
            self.assertEqual(token, "dummy-secret")
            if isinstance(response, Exception):
                raise response
            return response

        with patch.object(accounts, "load_credential", return_value=self.credential), \
                patch.object(accounts, "request_json", request):
            row, = accounts.read_all(self.data)
        self.assertNotIn("dummy-secret", json.dumps(row))
        return row

    def test_moonshot_uses_region_and_available_balance_including_vouchers(self):
        for realm, currency in [("cn", "CNY"), ("ai", "USD")]:
            with self.subTest(realm=realm):
                self.register("moonshot", realm=realm)
                row = self.query({"code": 0, "data": {"available_balance": 49.58894, "cash_balance": 3}},
                                 f"https://api.moonshot.{realm}/v1/users/me/balance")
                self.assertEqual(row["provider"], "moonshot")
                self.assertEqual(row["windows"][0]["amount"], 49.58894)
                self.assertEqual(row["windows"][0]["currency"], currency)

    def test_moonshot_error_code_does_not_report_a_live_balance(self):
        self.register("moonshot")
        row = self.query({"code": 12, "data": {"available_balance": 42}},
                         "https://api.moonshot.cn/v1/users/me/balance")
        self.assertEqual(row["status"], "unavailable")

    def test_kilo_zero_dollars_is_live_and_auth_error_clears_cache(self):
        self.register("kilo", "token")
        url = "https://api.kilo.ai/api/profile/balance"
        row = self.query({"balance": 0, "isDepleted": True}, url)
        self.assertEqual(row["windows"][0]["amount"], 0)
        self.assertEqual(row["windows"][0]["currency"], "USD")
        self.assertEqual(row["status"], "live")
        expired = self.query(HTTPError(url, 401, "dummy-secret", {}, None), url)
        self.assertEqual(expired["status"], "authentication")
        self.assertNotIn("windows", expired)
        for malformed in ({}, {"balance": False}, {"balance": "NaN"}):
            self.assertEqual(self.query(malformed, url)["status"], "unavailable")

    def test_synthetic_shows_remaining_percentage_and_reset(self):
        self.register("synthetic")
        url = "https://api.synthetic.new/v2/quotas"
        response = {"subscription": {"limit": 120, "requests": 30, "renewsAt": "2030-01-01T00:00:00Z"}}
        window, = self.query(response, url)["windows"]
        self.assertEqual(window["remaining"], 75)
        self.assertEqual(window["resetsAt"], 1893456000)
        self.assertEqual(self.query({"subscription": {"limit": 120, "requests": 121}}, url)["windows"][0]["remaining"], 0)

    def test_synthetic_missing_or_invalid_counters_are_unavailable(self):
        self.register("synthetic")
        for data in ({}, {"limit": 0, "requests": 0}, {"limit": 10}, {"limit": 10, "requests": -1}):
            row = self.query({"subscription": data}, "https://api.synthetic.new/v2/quotas")
            self.assertEqual(row["status"], "unavailable")

    def test_changed_metadata_cannot_route_a_saved_key_to_another_provider(self):
        self.register("dsh")
        (self.folder / "metadata.json").write_text('{"provider":"kimi"}')
        self.assertEqual(self.query({})["status"], "authentication")

    def test_legacy_deepseek_keys_still_work(self):
        self.register("dsh")
        self.credential = {"method": "key", "secret": "dummy-secret", "realm": "cn"}
        row = self.query({"balance_infos": [{"total_balance": "12.3", "currency": "CNY"}]},
                         "https://api.deepseek.com/user/balance")
        self.assertEqual(row["windows"][0]["amount"], 12.3)

    def test_grok_redirect_does_not_forward_personal_token(self):
        self.register("grok", "token")

        def redirect(request, **kwargs):
            self.assertEqual(request.get_header("Authorization"), "Bearer dummy-secret")
            redirected = HTTPRedirectHandler().redirect_request(
                request, None, 302, "Found", {}, "https://other.example.com/")
            self.assertIsNone(redirected.get_header("Authorization"))
            raise OSError("offline")

        with patch.object(accounts, "urlopen", redirect):
            self.assertEqual(self.query({})["status"], "unavailable")
