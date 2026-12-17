"""Publish connection changes independently of the slower battery scan."""
import argparse
import json
import msvcrt
import os
from pathlib import Path
from queue import Empty, Queue
import subprocess
import sys
from threading import Thread
import time

from hid_reader import akg, razer
from reader_runtime import own_process_tree, watch_parent

ROOT = Path(__file__).parent
NO_WINDOW = getattr(subprocess, 'CREATE_NO_WINDOW', 0)
BLUETOOTH = str(ROOT / 'bluetooth-battery-reader.exe')
ERRORS = (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired)


def command_output(command, timeout, encoding='utf-8'):
    result = subprocess.run(command, capture_output=True, text=True, encoding=encoding,
                            timeout=timeout, creationflags=NO_WINDOW)
    if result.returncode:
        raise RuntimeError(result.stderr.strip()[-500:])
    return json.loads(result.stdout)


def razer_battery():
    devices, errors = [], []
    try:
        mouse, diagnostics = razer()
        if mouse:
            devices.append(mouse)
        elif diagnostics:
            errors.append('Razer: ' + diagnostics[-1])
    except OSError as error:
        errors.append('Razer: ' + str(error))
    return {'devices': devices, 'errors': errors}


def other_batteries():
    try:
        scan = command_output([sys.executable, str(ROOT / 'generic_reader.py')], 18)
        return {'devices': scan['devices'], 'errors': scan.get('errors', [])[-8:],
                'receivers': scan.get('receivers', [])}
    except ERRORS as error:
        return {'devices': [], 'errors': ['Extended HID: ' + str(error)]}


class HeadsetReader:
    def __init__(self):
        self.previous = None
        self.offline_samples = 0

    def read(self):
        headset, errors = akg()
        if headset and headset.get('connected') is False:
            self.offline_samples += 1
            # Another client can consume one battery reply. Confirm the
            # headset's absence twice before changing a known online state.
            if self.previous and self.previous.get('connected') and self.offline_samples < 2:
                headset = self.previous
        else:
            self.offline_samples = 0
        if headset:
            self.previous = headset
        elif not errors:
            self.previous = None
        return {'devices': [headset] if headset else [], 'errors': errors[-1:] if not headset else []}


def report(updates, source, data):
    updates.put((source, time.monotonic(), data))


def scan_bluetooth(updates):
    while True:
        try:
            # Closing the reader (including a forced stop) closes this pipe.
            # The helper exits on EOF without a separate stop action.
            with subprocess.Popen([BLUETOOTH, '--watch'], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                  text=True, encoding='utf-8', creationflags=NO_WINDOW) as process:
                try:
                    while True:
                        line = process.stdout.readline()
                        if not line:
                            raise RuntimeError('connection reader exited')
                        report(updates, 'Bluetooth', json.loads(line))
                        time.sleep(.25)
                        process.stdin.write('\n')
                        process.stdin.flush()
                finally:
                    if process.poll() is None:
                        process.terminate()
        except ERRORS as error:
            report(updates, 'Bluetooth', {'devices': [], 'errors': [str(error)]})
            time.sleep(5)


def scan_periodically(updates, source, read, interval):
    while True:
        started = time.monotonic()
        try:
            data = read()
        except ERRORS as error:
            data = {'devices': [], 'errors': [str(error)]}
        report(updates, source, data)
        time.sleep(max(.05, interval - (time.monotonic() - started)))


def device_key(device):
    return device.get('id') or device.get('name')


def combine(bluetooth, headset, mouse, other):
    usb = headset['devices']
    # The receiver's successful reading takes precedence over the same headset on Bluetooth.
    usb_connected = {d.get('name') for d in usb if d.get('connected') is True}
    devices = [d for d in bluetooth['devices'] if d.get('name') not in usb_connected]
    devices.extend(usb)
    devices.extend(mouse['devices'])
    devices.extend(other['devices'])
    errors = [error for data in (bluetooth, headset, mouse, other) for error in data.get('errors', [])]
    connected_keys = {device_key(d) for d in devices if d.get('connected') is True}
    devices = [d for d in devices if d.get('connected') is not False or device_key(d) not in connected_keys]
    return {'devices': devices, 'error': '; '.join(errors) or None}


def track_source_devices(data, known):
    """Keep explicit disconnects only after a source completed a clean inventory."""
    devices = data.get('devices', [])
    current = {device_key(d): d for d in devices if d.get('name')}
    for key, previous in known.items():
        if key in current:
            continue
        if data.get('errors'):
            current[key] = previous
        elif (previous.get('source') == 'logitech-hidpp' and previous.get('connected') is not False
              and key.rpartition(':')[0] in data.get('receivers', ())):
            # HID++ IDs are "<receiver group>:<slot>". A missing battery reply
            # gives no link state. The notification bridge preserves the last known
            # connection across nulls, so waking up is not a new connection.
            current[key] = {**previous, 'connected': None, 'charging': None}
        else:
            current[key] = {**previous, 'connected': False}
    known.update(current)
    return {**data, 'devices': list(current.values())}


def publish(dest, data):
    data = {**data, 'at': int(time.time() * 1000)}
    temp = dest.with_suffix('.tmp')
    temp.write_text('globalThis.deliverBattery(' + json.dumps(data, ensure_ascii=False) + ');\n',
                    encoding='utf-8')
    os.replace(temp, dest)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--plugin-dir', type=Path, required=True)
    parser.add_argument('--once', action='store_true')
    args = parser.parse_args()
    args.plugin_dir.mkdir(parents=True, exist_ok=True)
    if not args.once:
        watch_parent(os.getppid(), lambda: os._exit(0))
    # Hold a single writer per snapshot directory, including across app restarts.
    # A second host can read the existing snapshot while its worker waits.
    with (args.plugin_dir / 'reader.lock').open('a+b') as lock:
        lock.seek(0)
        while True:
            try:
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                break
            except PermissionError:
                if args.once:
                    raise SystemExit('Device reader already running in this directory')
                time.sleep(1)
        if not args.once:
            try:
                own_process_tree()
            except OSError:
                # Some hosts restrict nested jobs. Parent monitoring still applies.
                pass
        run(args.plugin_dir / 'snapshot.js', args.once)


def run(dest, once):
    headset_reader = HeadsetReader()
    if once:
        try:
            bluetooth = command_output([BLUETOOTH, '--once'], 15)
        except ERRORS as error:
            bluetooth = {'devices': [], 'errors': [str(error)]}
        try:
            headset = headset_reader.read()
        except OSError as error:
            headset = {'devices': [], 'errors': [str(error)]}
        publish(dest, combine(bluetooth, headset, razer_battery(), other_batteries()))
        return

    updates = Queue()
    sources = ('Bluetooth', 'AKG', 'Razer', 'HID')
    Thread(target=scan_bluetooth, args=(updates,), daemon=True).start()
    Thread(target=scan_periodically, args=(updates, 'AKG', headset_reader.read, .5), daemon=True).start()
    Thread(target=scan_periodically, args=(updates, 'Razer', razer_battery, .5), daemon=True).start()
    Thread(target=scan_periodically, args=(updates, 'HID', other_batteries, 20), daemon=True).start()
    latest = {}
    known_by_source = {source: {} for source in sources}
    previous, published_at = None, 0
    while True:
        try:
            source, read_at, data = updates.get(timeout=1)
            data = track_source_devices(data, known_by_source[source])
            latest[source] = read_at, data
        except Empty:
            pass
        # The first complete reading is the startup baseline, including existing HID devices.
        if len(latest) < len(sources):
            continue
        now = time.monotonic()
        fresh = [data if now - read_at < 90 else {'devices': []}
                 for read_at, data in (latest[source] for source in sources)]
        data = combine(*fresh)
        if data != previous or now - published_at >= 20:
            publish(dest, data)
            previous, published_at = data, now


if __name__ == '__main__':
    main()
