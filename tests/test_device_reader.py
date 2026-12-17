"""Run with runtime/python.exe -B -m unittest discover -s tests -p test_device_reader.py."""
from contextlib import contextmanager, redirect_stdout
import io
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import time
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import generic_reader
import hid_win
import reader


MOUSE = dict(id='rx:1', name='G304', source='logitech-hidpp', transport='2.4G',
             kind='mouse', connected=True, battery=90, charging=False)
RECEIVER = hid_win.HidInterface('test', 0x046d, 0xc53f, 0, 0xff00, 2, 20, 20, 0,
                               'G304', '', '', group='rx')


def scan_mouse(*, cold=False):
    """Simulate valid HID++ replies and a receiver that can go silent on timeout."""
    attempts = iter([True, False] if cold else [False])

    @contextmanager
    def open_handle(path, write):
        yield SimpleNamespace(silent=next(attempts, True), drain=lambda: None)

    def reply(dev, slot, feature, function, params=b''):
        if slot == 0xff:
            dev.silent = True
        if dev.silent or slot != 1:
            return None
        if feature == 0 and params == bytes.fromhex('1000'):
            return bytes([0x11, 1, 0, 1, 5, 0, 0]).ljust(20, b'\0')
        if feature == 5:
            return bytes([0x11, 1, 5, 1, 90, 0, 0]).ljust(20, b'\0')
        return None

    with patch.object(hid_win, 'HidDevice', open_handle), patch.object(generic_reader, 'hidpp_call', reply):
        return generic_reader.logitech(RECEIVER, time.monotonic() + 5)


class ConnectionTests(unittest.TestCase):
    def setUp(self):
        self.known = {}

    def sample(self, devices=(), receivers=('rx',), errors=()):
        scan = dict(devices=list(devices), errors=list(errors), receivers=list(receivers))
        with patch.object(reader, 'command_output', return_value=scan):
            data = reader.other_batteries()
        return reader.track_source_devices(data, self.known)['devices'][0]

    def test_silent_receiver_is_not_a_disconnect_even_after_many_polls(self):
        self.sample([MOUSE])
        for _ in range(8):
            self.assertIsNot(self.sample()['connected'], False)
        self.assertIsNone(self.sample()['connected'])
        self.assertEqual(self.sample([{**MOUSE, 'battery': 89}]), {**MOUSE, 'battery': 89})

    def test_hid_inventory_keeps_receiver_identity_without_a_battery_reply(self):
        iface = hid_win.HidInterface('test', 0x046d, 0xc53f, 0, 1, 2, 9, 0, 0, '', '', '', group='rx')
        output = io.StringIO()
        with patch.object(hid_win, 'enumerate_hid', return_value=[iface]), redirect_stdout(output):
            runpy.run_path(str(reader.ROOT / 'generic_reader.py'), run_name='__main__')
        report = json.loads(output.getvalue())
        self.assertEqual(report['devices'], [])
        self.assertEqual(report.get('receivers'), ['rx'])

    def test_g304_reads_paired_mouse_before_a_silent_receiver_probe(self):
        self.assertEqual(scan_mouse(), [(1, 'G304', 90, False)])

    def test_g304_can_recover_an_empty_scan_on_a_fresh_handle(self):
        self.assertEqual(scan_mouse(cold=True), [(1, 'G304', 90, False)])

    def test_unplug_after_silence_and_reconnect(self):
        self.sample([MOUSE])
        self.sample()
        self.assertIs(self.sample(receivers=['different'])['connected'], False)
        self.assertIs(self.sample()['connected'], False)
        self.assertIs(self.sample([MOUSE])['connected'], True)

    def test_failed_inventory_does_not_prove_unplug(self):
        self.sample([MOUSE])
        self.assertIs(self.sample(receivers=[], errors=['timeout'])['connected'], True)
        self.assertIs(self.sample(receivers=[])['connected'], False)

    def test_explicit_disconnect_is_immediate(self):
        self.sample([MOUSE])
        self.assertIs(self.sample([{**MOUSE, 'connected': False}])['connected'], False)


# Feed deterministic sensor samples but use real processes, locks and snapshot files.
WORKER = """
import os, reader, sys
from pathlib import Path
name, owner = sys.argv[1:3]
if owner:
    os.getppid = lambda: int(owner)
del sys.argv[1:3]
def sample(queue, source='Bluetooth', *unused):
    devices = [dict(name=name, connected=True)] if source == 'HID' else []
    reader.report(queue, source, dict(devices=devices))
reader.scan_bluetooth = reader.scan_periodically = sample
Path(sys.argv[2], name + '.ready').touch()
reader.main()
"""


class LifetimeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)

    def spawn(self, *args):
        proc = subprocess.Popen([sys.executable, '-B', '-c', *args])
        self.addCleanup(proc.wait, 5)
        self.addCleanup(proc.kill)
        return proc

    def wait_for(self, predicate):
        end = time.monotonic() + 5
        while not predicate():
            if time.monotonic() >= end:
                self.fail('reader did not reach expected state')
            time.sleep(.025)

    def current(self):
        path = self.folder / 'snapshot.js'
        if not path.exists():
            return None
        raw = path.read_text(encoding='utf-8')
        return json.loads(raw.split('(', 1)[1].rsplit(')', 1)[0])['devices'][0]['name']

    def worker(self, name, owner=''):
        return self.spawn(WORKER, name, str(owner), '--plugin-dir', str(self.folder))

    def test_reader_exits_when_its_host_dies(self):
        host = self.spawn('import time; time.sleep(30)')
        child = self.worker('one', host.pid)
        self.wait_for(lambda: self.current() == 'one')
        host.kill()
        host.wait(5)
        self.wait_for(lambda: child.poll() is not None)

    def test_second_reader_waits_and_takes_over_only_after_release(self):
        first = self.worker('one')
        self.wait_for(lambda: self.current() == 'one')
        second = self.worker('two')
        self.wait_for(lambda: (self.folder / 'two.ready').exists())
        time.sleep(.4)
        self.assertEqual(self.current(), 'one')
        self.assertIsNone(second.poll())
        first.kill()
        first.wait(5)
        self.wait_for(lambda: self.current() == 'two')
