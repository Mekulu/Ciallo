"""Exercise the bundled account worker over real pipes with a local test peer."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest
from unittest.mock import patch

import codex_client
import tracked_accounts
import tracked_auth


PEER = r"""
import json, os, sys
from pathlib import Path
def recv():
    return json.loads(sys.stdin.readline())
def send(msg):
    print(json.dumps(msg), flush=True)
init = recv()
assert init['method'] == 'initialize'
send({'id': init['id'], 'result': {'userAgent': 'test'}})
assert recv()['method'] == 'initialized'
request = recv()
if request['method'] == 'account/read':
    send({'id': request['id'], 'result': {'account': {'type': 'chatgpt', 'email':'qa@example.test', 'planType':'plus'}}})
    limits = recv()
    assert limits['method'] == 'account/rateLimits/read'
    send({'id': limits['id'], 'result': {'rateLimits': {'primary': {'usedPercent': 23}}}})
    sys.exit()
assert request['method'] == 'account/login/start'
home = Path(os.environ['CODEX_HOME'])
case = json.loads((home / 'metadata.json').read_text())['case']
kind = request['params']['type']
assert kind == ('chatgptDeviceCode' if case == 'device' else 'chatgpt')
reply = {'type':kind, 'loginId':'target'}
if case == 'device':
    reply.update(verificationUrl='https://auth.openai.com/codex/device', userCode='AA11-BB22')
elif case == 'unsafe':
    reply.update(authUrl='https://auth.openai.com@not-openai.example/login')
else:
    reply.update(authUrl='https://auth.openai.com/oauth/authorize?state=fixture')
send({'id':request['id'], 'result':reply})
send({'method':'account/login/completed', 'params': {'loginId':'other', 'success':False}})
if case != 'failed':
    (home / 'auth.json').write_text(json.dumps({'tokens':{'access_token':'fixture-only'}}))
send({'method':'account/login/completed', 'params':{'loginId':'target', 'success':case != 'failed'}})
"""


class CodexDiscoveryTests(unittest.TestCase):
    def test_npm_command_shim_resolves_to_the_native_executable(self):
        with tempfile.TemporaryDirectory() as folder:
            npm = Path(folder) / "npm"
            cli = npm / "node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/codex/codex.exe"
            cli.parent.mkdir(parents=True)
            cli.touch()
            (npm / "codex.cmd").touch()
            with patch.dict(os.environ, {"PATH": str(npm), "APPDATA": folder, "LOCALAPPDATA": folder, "CODEX_QUOTA_EXE": ""}):
                try:
                    found = codex_client.find_codex()
                except codex_client.QuotaError:
                    self.fail("did not find Windows CLI behind the npm shim")
                self.assertEqual(Path(found), cli)


class CodexLoginTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.folder = self.root / 'tracked-codex' / '1001'
        self.folder.mkdir(parents=True)
        self.opened = []
        self.enterContext(patch.object(os, 'startfile', self.opened.append))
        original = subprocess.Popen

        def launch(command, **kwargs):
            self.assertEqual(command[-1], 'app-server')
            self.assertIn('cli_auth_credentials_store="file"', command)
            self.assertEqual(kwargs['env']['CODEX_HOME'], str(self.folder))
            return original([sys.executable, '-B', '-c', PEER], **kwargs)

        self.enterContext(patch.object(codex_client, 'find_codex', return_value='codex.exe'))
        self.enterContext(patch.object(subprocess, 'Popen', launch))

    def login(self, case):
        (self.folder / 'metadata.json').write_text(json.dumps({
            'provider': 'codex', 'method': 'device' if case == 'device' else 'browser', 'case': case}))
        tracked_accounts.run(self.folder)
        return json.loads((self.folder / 'authorization.json').read_text())

    def test_browser_opens_once_and_matches_its_own_login(self):
        auth = self.login('browser')
        self.assertEqual(self.opened, ['https://auth.openai.com/oauth/authorize?state=fixture'])
        self.assertEqual(auth['authUrl'], self.opened[0])
        self.assertGreater(auth['expiresAt'], time.time())
        self.assertTrue(codex_client.oauth_credentials(self.folder))

    def test_device_code_and_retry_link_survive_missing_default_browser(self):
        with patch.object(os, 'startfile', side_effect=OSError):
            auth = self.login('device')
        self.assertFalse(auth['opened'])
        self.assertEqual(auth['userCode'], 'AA11-BB22')
        self.assertEqual(auth['authUrl'], 'https://auth.openai.com/codex/device')

    def test_untrusted_url_never_reaches_windows(self):
        with self.assertRaises(tracked_auth.AuthorizationError):
            self.login('unsafe')
        self.assertFalse(self.opened)
        self.assertFalse((self.folder / 'authorization.json').exists())

    def test_failed_callback_does_not_count_old_credentials_as_a_login(self):
        (self.folder / 'auth.json').write_text('{"tokens":{"access_token":"previous"}}')
        with self.assertRaises(tracked_auth.AuthorizationError):
            self.login('failed')
        self.assertEqual(codex_client.oauth_credentials(self.folder)[0], 'previous')

    def test_existing_quota_rpc_still_reads_the_requested_account(self):
        value = codex_client.read_rpc_limits(5, None, None, self.folder)
        self.assertEqual(value['windows'][0]['remaining'], 77)
        self.assertEqual(value['account']['label'], 'q***@example.test')

    def test_expired_token_does_not_overwrite_local_login(self):
        local = self.root / "local"
        local.mkdir()
        (local / "auth.json").write_text('{"auth_mode":"apikey"}')
        (self.folder / "auth.json").write_text(json.dumps({"tokens": {
            "account_id": "fixture", "access_token": "header.eyJleHAiOjF9.signature"}}))
        with self.assertRaises(ValueError):
            tracked_accounts.switch_codex(self.folder, local)
        self.assertEqual((local / "auth.json").read_text(), '{"auth_mode":"apikey"}')


if __name__ == '__main__':
    unittest.main()
