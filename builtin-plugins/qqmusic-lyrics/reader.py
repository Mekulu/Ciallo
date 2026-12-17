"""Write QQ Music's Windows media session into the plugin's local resource."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
from queue import Empty, Full, Queue
import subprocess
from threading import Event, Thread
import time
import unicodedata
from reader_runtime import Backoff


def snapshot(event, local=False):
    now = int(time.time() * 1000)
    s = event.get('session') or {}
    player = s.get('player')
    if not event.get('ok') or not s.get('title') or player != ('local' if local else 'qq'):
        return {'state': 'idle', 'at': now}
    playing = bool(s.get('playing'))
    updated = s.get('lastUpdatedMs') or 0
    elapsed = max(0, now - updated) if playing and updated > 946684800000 else 0
    if not local:
        elapsed = min(5000, elapsed)
    rate = s.get('playbackRate') or 1
    pos = max(0, (s.get('positionMs') or 0) + elapsed * rate)
    duration = s.get('durationMs') or 0
    if duration: pos = min(pos, duration)
    return {'state': 'ready', 'at': now, 'title': s['title'], 'artist': s.get('artist', ''),
            'album': s.get('album', ''), 'position': pos, 'duration': duration,
            'playing': playing, 'rate': rate,
            **({'hasTimeline': bool(duration or s.get('positionMs') or updated > 946684800000)} if local else {})}


def write_script(path, callback, value):
    tmp = path.with_suffix('.tmp')
    tmp.write_text(f'globalThis.{callback}({json.dumps(value, ensure_ascii=False)});\n', encoding='utf-8')
    os.replace(tmp, path)


MEDIA = {'.mp4', '.mkv', '.webm', '.avi', '.mov', '.m4v', '.ts', '.wmv', '.flv', '.rmvb',
         '.wav', '.mp3', '.flac', '.m4a', '.aac', '.ogg'}
SUBTITLES = {'.srt', '.ass', '.ssa', '.vtt', '.lrc'}


def has_captions(text, extension):
    """Ignore metadata, empty timing cues and formatting-only lines."""
    def visible(value):
        return bool(re.sub(r'<[^>]*>|\{\\[^}]*\}|\\[Nnh]|\u200b|\ufeff|&nbsp;', '', value).strip())

    if extension == '.lrc':
        for line in text.splitlines():
            cue = re.match(r'^\s*(?:\[\d+:\d{1,2}(?:[.:]\d+)?\]\s*)+', line)
            if cue and visible(line[cue.end():]):
                return True
    elif extension in ('.ass', '.ssa'):
        for line in text.splitlines():
            if line.lstrip().lower().startswith('dialogue:'):
                fields = line.split(',', 9)
                if len(fields) == 10 and visible(fields[-1]):
                    return True
    else:
        clock = r'(?:\d+:)?\d{1,2}:\d{2}(?:[.,]\d+)?'
        timing = re.compile(rf'^\s*{clock}\s*-->\s*{clock}')
        in_cue = False
        for line in text.splitlines():
            if timing.match(line):
                in_cue = True
            elif not line.strip():
                in_cue = False
            elif in_cue and visible(line):
                return True
    return False


def track_name(title):
    file = Path(title)
    stem = file.stem if file.suffix.lower() in MEDIA | SUBTITLES else file.name
    return ''.join(char for char in unicodedata.normalize('NFKC', stem).casefold() if char.isalnum())


def sidecar(directory, stem):
    prefix = stem.casefold() + '.'
    files = [file for file in directory.iterdir()
             if file.name.casefold().startswith(prefix) and file.suffix.lower() in SUBTITLES and file.is_file()]
    exact = [file for file in files if file.stem.casefold() == stem.casefold()]
    matches = exact or files
    return matches[0] if len(matches) == 1 else None


def windows_media(title):
    file = Path(title)
    names = [file.name] if file.suffix.lower() in MEDIA else [file.name + ext for ext in sorted(MEDIA)]
    terms = ' OR '.join("System.FileName = '" + name.replace("'", "''") + "'" for name in names)
    query = 'SELECT TOP 16 System.ItemPathDisplay FROM SYSTEMINDEX WHERE ' + terms
    script = """
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$recent = [Environment]::GetFolderPath('Recent')
if ($recent) {
    $shell = New-Object -ComObject WScript.Shell
    Get-ChildItem -LiteralPath $recent -Filter '*.lnk' -File | ForEach-Object {
        if ($_.BaseName -eq $env:WAKU_SUBTITLE_NAME -or $_.BaseName -eq $env:WAKU_SUBTITLE_STEM) {
            $shell.CreateShortcut($_.FullName).TargetPath
        }
    }
}
$connection = [System.Data.OleDb.OleDbConnection]::new("Provider=Search.CollatorDSO;Extended Properties='Application=Windows';")
try {
    $connection.Open()
    $command = $connection.CreateCommand()
    $command.CommandText = $env:WAKU_SUBTITLE_QUERY
    $reader = $command.ExecuteReader()
    while ($reader.Read()) { if (!$reader.IsDBNull(0)) { $reader.GetString(0) } }
} finally { $connection.Dispose() }
"""
    try:
        result = subprocess.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command', script],
                                env={**os.environ, 'WAKU_SUBTITLE_QUERY': query, 'WAKU_SUBTITLE_NAME': file.name,
                                     'WAKU_SUBTITLE_STEM': file.stem if file.suffix.lower() in MEDIA else file.name}, capture_output=True,
                                encoding='utf-8', errors='replace', timeout=2,
                                creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        return [Path(line) for line in result.stdout.splitlines() if line]
    except (OSError, subprocess.TimeoutExpired):
        return []


class LocalSubtitles:
    def __init__(self, config, plugin_dir):
        from embedded_subtitles import EmbeddedSubtitles
        self.embedded = EmbeddedSubtitles()
        self.config = config
        self.plugin_dir = plugin_dir
        self.source = None
        self.path = None
        self.check_at = 0
        self.track = None
        self.empty_track = None

    def resolve(self, title):
        file = Path(title)
        media_path = file if file.is_absolute() and file.suffix.lower() in MEDIA and file.is_file() else None
        if media_path:
            found = sidecar(media_path.parent, media_path.stem)
            if found:
                return found
        settings = json.loads(self.config.read_text(encoding='utf-8-sig'))
        folder = str(settings.get('plugins', {}).get('local-lyrics', {}).get('Folder') or '').strip().strip('"')
        key = track_name(title)
        if folder:
            directory = Path(folder).expanduser()
            if directory.is_dir():
                found = sidecar(directory, file.stem if file.suffix.lower() in MEDIA else file.name)
                if found:
                    return found
                matches = [path for path in directory.glob('*')
                           if path.suffix.lower() in SUBTITLES and track_name(path.name) == key and path.is_file()]
                if len(matches) == 1:
                    return matches[0]
        if media_path:
            return self.embedded.lookup(media_path)
        media = set(windows_media(title))
        for name in ('Videos', 'Downloads', 'Desktop', 'Music'):
            directory = Path.home() / name
            media.update(path for path in directory.glob('*') if path.suffix.lower() in MEDIA and track_name(path.name) == key)
        matches = [path for path in media if path.is_file() and track_name(path.name) == key]
        return sidecar(matches[0].parent, matches[0].stem) if len(matches) == 1 else None

    def update(self, data, player, media_path=''):
        try:
            return self._update(data, player, media_path)
        except (OSError, ValueError):
            # Publish idle even if a file disappears during a track change.
            self.source = None
            return {'state': 'idle', 'at': data['at']}

    def _update(self, data, player, media_path):
        idle = {'state': 'idle', 'at': data['at']}
        if data['state'] != 'ready':
            self.embedded.reset()
            self.source = None
            return idle
        now = time.monotonic()
        title = media_path or data['title']
        if title != self.source or now >= self.check_at:
            if title != self.source:
                self.embedded.reset()
            self.path = self.resolve(title)
            self.source = title
            self.check_at = now + (.3 if self.embedded.pending else 30 if self.path else 10)
        path = self.path
        if not path or not path.is_file():
            return idle
        stat = path.stat()
        if not stat.st_size or stat.st_size > 2 * 1024 * 1024:
            return idle
        key = (str(path), stat.st_mtime_ns, stat.st_size)
        if key == self.empty_track:
            return idle
        track = hashlib.sha256(repr(key).encode('utf-8')).hexdigest()
        if self.track != key:
            raw = path.read_bytes()
            try:
                text = raw.decode('utf-16' if raw.startswith((b'\xff\xfe', b'\xfe\xff')) else 'utf-8-sig')
            except UnicodeDecodeError:
                text = raw.decode('gb18030', errors='replace')
            if not has_captions(text, path.suffix.lower()):
                self.empty_track = key
                return idle
            write_script(self.plugin_dir / 'track.js', 'deliverLocalTrack', {'id': track, 'text': text, 'format': path.suffix.lower()})
            self.track = key
        return {**data, 'track': track, 'artist': player}


def helper_lines(child, stopped):
    lines = Queue(maxsize=16)

    def enqueue(line):
        while not stopped.is_set():
            try:
                lines.put(line, timeout=.25)
                return
            except Full:
                continue

    def read():
        try:
            for line in child.stdout:
                enqueue(line)
                if stopped.is_set():
                    break
        except (OSError, UnicodeError):
            pass
        finally:
            enqueue(None)

    Thread(target=read, name="SMTC helper output", daemon=True).start()
    while True:
        try:
            line = lines.get(timeout=15)
        except Empty:
            return  # The manager retries a stalled helper with backoff.
        if line is None:
            return
        yield line


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--plugin-dir', type=Path, required=True)
    parser.add_argument('--local-config', type=Path)
    args = parser.parse_args()
    args.plugin_dir.mkdir(parents=True, exist_ok=True)
    helper = Path(__file__).with_name('reader') / 'smtc-helper.exe'
    local = LocalSubtitles(args.local_config, args.plugin_dir) if args.local_config else None
    command = [str(helper), '--watch', '--interval=200', f'--parent={os.getpid()}']
    if local:
        from potplayer import PotPlayer
        potplayer = PotPlayer()
        command.append('--local')
    child = subprocess.Popen(command, stdout=subprocess.PIPE,
                             stderr=subprocess.DEVNULL, text=True, encoding='utf-8',
                             creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
    dest = args.plugin_dir / 'playback.js'
    stopped = Event()
    retry = Backoff(.2, 5)
    try:
        for line in helper_lines(child, stopped):
            try:
                event = json.loads(line)
                if local:
                    direct = potplayer.read()
                    if direct:
                        event = {'ok': True, 'session': direct}
                data = snapshot(event, local=bool(local))
                if local:
                    session = event.get('session') or {}
                    source = session.get('source', '')
                    data = local.update(data, Path(source.split('!')[-1]).stem, session.get('mediaPath', ''))
                write_script(dest, 'deliverLocalPlayback' if local else 'deliverQQPlayback', data)
                retry.reset()
            except (ValueError, OSError):
                stopped.wait(retry.fail())
    finally:
        stopped.set()
        try:
            if local:
                local.embedded.reset()
        finally:
            if child.poll() is None:
                child.terminate()
            try:
                child.wait(timeout=2)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=2)

if __name__ == '__main__':
    main()
