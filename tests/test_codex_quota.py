"""Offline regression tests for the quota reader. No user login or network calls."""
from pathlib import Path
from io import BytesIO
import tempfile
import time
import unittest
from unittest.mock import patch

import agent_accounts
import app
import codex_client as client


AUTH = ("test", "qa@example.test", "team-a", "plus")
ACCOUNT, IDENTITY = client.account_details(AUTH[1], AUTH[3], AUTH[2])
WINDOWS = client.parse_windows({"rateLimits": {"primary": {
    "usedPercent": 23, "windowDurationMins": 300,
}}})


class CodexQuotaTests(unittest.TestCase):
    def test_token_rotation_is_allowed_only_for_the_same_login_and_workspace(self):
        def read_with(updated):
            response = BytesIO(b'{"rate_limit":{"primary_window":{"used_percent":23}}}')
            with patch.object(client, "urlopen", return_value=response), \
                    patch.object(client, "oauth_credentials", return_value=updated):
                return client.read_oauth_limits(AUTH, 1)

        result = read_with(("renewed", *AUTH[1:]))
        self.assertEqual(result["identity"], IDENTITY)
        self.assertEqual(result["windows"][0]["remaining"], 77)
        for other in (None, ("changed", AUTH[1], "team-b", "plus"),
                      ("changed", "qb@example.test", AUTH[2], "plus")):
            with self.assertRaises(client.QuotaError):
                read_with(other)

    def test_first_request_uses_the_apps_network_settings(self):
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(agent_accounts, "read_json", return_value={"netProxy": {"mode": "none"}}) as config, \
                patch.object(agent_accounts.urllib.request, "install_opener") as install:
            app.Ciallo(47235, Path(directory) / "builtin-plugins" / "codex-quota")
            config.assert_called_once_with(Path(directory).resolve() / "config.json")
            install.assert_called_once()

    def test_empty_named_bucket_falls_back_to_usable_limits(self):
        result = client.parse_windows({
            "rateLimitsByLimitId": {"codex": {"primary": {"usedPercent": None}}},
            "rateLimits": {"primary": {"usedPercent": 0, "windowDurationMins": 300}},
        })
        self.assertEqual(result[0]["remaining"], 100)
        with self.assertRaises(client.QuotaError):
            client.oauth_windows({"rate_limit": {"primary_window": {}}})

    def test_retry_without_rpc_keeps_only_the_same_accounts_recent_sample(self):
        worker = app.Worker(None, 5, 20)
        worker.snapshot = {"account": ACCOUNT, "identity": IDENTITY, "windows": WINDOWS, "at": time.time()}
        with patch.object(client, "oauth_credentials", return_value=AUTH), \
                patch.object(client, "_oauth_retry", (IDENTITY, time.monotonic() + 60)), \
                patch.object(client, "read_rpc_limits", side_effect=client.QuotaError("not_found")):
            worker.read()
        view = app.make_widget(worker.snapshot, worker.error, account=worker.account)["view"]
        self.assertEqual(view["status"], "cached")
        self.assertEqual(view["identity"], IDENTITY)
        self.assertEqual(view["windows"][0]["remaining"], 77)
        expired = app.make_widget(worker.snapshot, worker.error, now=time.time() + 301, account=worker.account)
        self.assertEqual(expired["view"]["windows"], [])
        with patch.object(app, "read_limits", side_effect=client.QuotaError("network", ACCOUNT, "team-b")):
            worker.read()
        self.assertIsNone(worker.snapshot)

    def test_tracked_failure_keeps_identity_even_during_backoff(self):
        with tempfile.TemporaryDirectory() as directory, \
                patch.object(agent_accounts, "oauth_credentials", return_value=AUTH), \
                patch.object(agent_accounts, "read_oauth_limits", side_effect=client.QuotaError("network")), \
                patch.object(agent_accounts, "read_rpc_limits", side_effect=client.QuotaError("timeout")):
            (Path(directory) / "101").mkdir()
            for _ in range(2):
                row, = agent_accounts.read_tracked(Path(directory))
                self.assertEqual(row.get("identity"), IDENTITY)
                self.assertNotIn("windows", row)

    def test_transient_error_without_sample_still_identifies_the_local_account(self):
        view = app.make_widget(None, "network", account=ACCOUNT, identity=IDENTITY)["view"]
        self.assertEqual(view.get("identity"), IDENTITY)
        self.assertEqual(view["windows"], [])
