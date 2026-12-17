"""Extract the preferred embedded text track using the bundled FFmpeg tools."""
import atexit
import json
import os
import subprocess
import tempfile
from pathlib import Path

TEXT_CODECS = {'subrip', 'ass', 'ssa', 'webvtt', 'mov_text', 'text', 'microdvd', 'mpl2', 'sami'}
MAX_BYTES = 2 * 1024 * 1024


class EmbeddedSubtitles:
    def __init__(self):
        self.key = None
        self.process = None
        self.directory = None
        self.result = None
        self.stage = None
        self.job = None
        runtime = Path(__file__).resolve().parents[2] / 'runtime'
        self.ffmpeg = str(runtime / 'ffmpeg.exe')
        self.ffprobe = str(runtime / 'ffprobe.exe')
        atexit.register(self.reset)

    @property
    def pending(self):
        return self.process is not None

    def reset(self):
        if self.process is not None:
            if self.process.poll() is None:
                self.process.kill()
            self.process.wait()
        self.process = None
        if self.job is not None:
            self.job.close()
            self.job = None
        self.result = self.key = self.stage = None
        if self.directory:
            self.directory.cleanup()
            self.directory = None

    def start(self, command, stage, output=subprocess.DEVNULL):
        if os.name == "nt" and self.job is None:
            self.job = ProcessJob()
        self.stage = stage
        self.process = subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=output,
                                        stderr=subprocess.DEVNULL,
                                        creationflags=getattr(subprocess, 'CREATE_NO_WINDOW', 0))
        if self.job is not None:
            try:
                self.job.assign(self.process)
            except OSError:
                self.process.kill()
                self.process.wait()
                self.process = None
                raise

    def lookup(self, media_path):
        path = Path(media_path)
        if path.suffix.lower() not in {'.mkv','.mp4','.m4v','.mov','.webm','.mka','.m4a','.ts','.avi'}:
            return None
        try:
            stat = path.stat()
            key = (path, stat.st_mtime_ns, stat.st_size)
            if self.key != key:
                self.reset()
                self.key = key
                self.directory = tempfile.TemporaryDirectory(prefix='waku-subtitles-')
                probe = Path(self.directory.name) / 'streams.json'
                with probe.open('wb') as output:
                    self.start([self.ffprobe, '-v', 'error', '-select_streams', 's',
                                '-show_entries', 'stream=index,codec_name:stream_disposition=default:stream_tags=language',
                                '-of', 'json', '-i', str(path)], 'probe', output)
                return None
            if self.process is None:
                return self.result
            status = self.process.poll()
            if status is None:
                return None
            self.process = None
            if status:
                return None
            folder = Path(self.directory.name)
            subtitle = folder / 'track.srt'
            if self.stage == 'probe':
                info = json.loads((folder/'streams.json').read_text(encoding='utf-8'))
                streams = [s for s in info.get('streams', []) if s.get('codec_name') in TEXT_CODECS]
                if streams:
                    def preference(stream):
                        lang = stream.get('tags', {}).get('language', '').lower()
                        return (bool(stream.get('disposition', {}).get('default')), lang in {'zh','zho','chi','chs','cht'})
                    selected = max(streams, key=preference)
                    self.start([self.ffmpeg, '-nostdin', '-v', 'error', '-i', str(path),
                                '-map', '0:'+str(selected['index']), '-c:s', 'srt', '-fs', str(MAX_BYTES),
                                '-f', 'srt', str(subtitle)], 'extract')
            elif 0 < subtitle.stat().st_size < MAX_BYTES:
                self.result = subtitle
            return self.result
        except (OSError, ValueError):
            return None


class ProcessJob:
    """Stop extraction children when the managed reader is terminated by its host."""
    def __init__(self):
        import ctypes as c
        from ctypes import wintypes as w

        class BasicLimits(c.Structure):
            _fields_ = [('process_time', c.c_int64), ('job_time', c.c_int64),
                        ('flags', w.DWORD), ('min_working_set', c.c_size_t),
                        ('max_working_set', c.c_size_t), ('active_processes', w.DWORD),
                        ('affinity', c.c_size_t), ('priority', w.DWORD), ('scheduling', w.DWORD)]

        class ExtendedLimits(c.Structure):
            _fields_ = [('basic', BasicLimits), ('io_counters', c.c_uint64 * 6),
                        ('process_memory', c.c_size_t), ('job_memory', c.c_size_t),
                        ('peak_process_memory', c.c_size_t), ('peak_job_memory', c.c_size_t)]

        self.kernel = c.WinDLL('kernel32', use_last_error=True)
        self.kernel.CreateJobObjectW.argtypes = [c.c_void_p, w.LPCWSTR]
        self.kernel.CreateJobObjectW.restype = w.HANDLE
        self.kernel.SetInformationJobObject.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD]
        self.kernel.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
        self.kernel.CloseHandle.argtypes = [w.HANDLE]
        self.handle = self.kernel.CreateJobObjectW(None, None)
        if not self.handle:
            raise c.WinError(c.get_last_error())
        limits = ExtendedLimits()
        limits.basic.flags = 0x2000  # JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        if not self.kernel.SetInformationJobObject(self.handle, 9, c.byref(limits), c.sizeof(limits)):
            error = c.WinError(c.get_last_error())
            self.close()
            raise error

    def assign(self, process):
        import ctypes as c
        if not self.kernel.AssignProcessToJobObject(self.handle, int(process._handle)):
            raise c.WinError(c.get_last_error())

    def close(self):
        if self.handle:
            self.kernel.CloseHandle(self.handle)
            self.handle = None
