import json
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import agent_accounts as reader


class HubTests(unittest.TestCase):
    def endpoints(self, pid):
        listeners = (b"TCP 127.0.0.1:8100 0.0.0.0:0 LISTENING 42\n"
                     b"TCP 127.0.0.1:8101 0.0.0.0:0 LISTENING 42\n")
        with TemporaryDirectory() as folder, patch.object(reader.subprocess, "run",
                return_value=SimpleNamespace(stdout=listeners)):
            path = Path(folder) / "hub_8101.json"
            path.write_text(json.dumps(dict(pid=pid, httpsPort=8100, httpPort=8101, csrfToken="test")))
            return list(reader.antigravity_hubs(Path(folder)))

    def test_hub_only_uses_matching_https_listener(self):
        self.assertEqual(self.endpoints(42), [("https", 8100, "test", True)])
        self.assertEqual(self.endpoints(43), [])

    def test_summary_without_profile_still_has_a_card(self):
        summary = {"response": {"groups": [{"displayName": "Gemini", "buckets": [
            {"window": "weekly", "remainingFraction": 0.75},
            {"window": "5h", "remainingFraction": 0}]}]}}
        with patch.object(reader, "antigravity_endpoints", return_value=self.endpoints(42)), \
                patch.object(reader, "request_json", side_effect=[summary, OSError()]) as rpc:
            result = reader.read_antigravity()
        self.assertEqual(rpc.call_args_list[0].kwargs["headers"]["X-Codeium-CSRF-Token"], "test")
        self.assertTrue(result["label"])
        self.assertEqual([(w["key"], w["remaining"]) for w in result["windows"]],
                         [("week", 75), ("5h", 0)])
