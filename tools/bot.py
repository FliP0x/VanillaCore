"""Drives Voxspire with players made of Mojang's own packet classes (tools/oracle/Bot.java)."""
import os, pathlib, queue, re, subprocess, threading, time
ROOT = pathlib.Path(__file__).resolve().parent.parent
REF = ROOT / 'reference/26.4.1'

def _together():
    """On Windows, what this script starts ends with it, also when the script itself is cut off."""
    if os.name != 'nt':
        return None
    import ctypes
    from ctypes import wintypes as w
    k = ctypes.WinDLL('kernel32', use_last_error=True)
    k.CreateJobObjectW.restype = w.HANDLE
    k.SetInformationJobObject.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]
    k.AssignProcessToJobObject.argtypes = [w.HANDLE, w.HANDLE]
    job = k.CreateJobObjectW(None, None)
    limits = (ctypes.c_uint64 * 18)()                       # JOBOBJECT_EXTENDED_LIMIT_INFORMATION, 144 bytes
    ctypes.cast(limits, ctypes.POINTER(ctypes.c_uint32))[4] = 0x2000    # kill when the last handle closes
    if not job or not k.SetInformationJobObject(job, 9, limits, ctypes.sizeof(limits)):
        return None
    return lambda process: k.AssignProcessToJobObject(job, int(process._handle))

_tie = _together()

def tied(process):
    if _tie:
        _tie(process)
    return process

class Server:
    def __init__(self, port, *options, exe=None):
        self.port = port
        # Tests start in a new world and leave nothing behind, unless they name a folder.
        if '--world' not in options:
            options = (*options, '--no-save')
        # Most tests want to know exactly what is where.
        if '--flat' not in options:
            options = (*options, '--flat', 'true')
        # Nor do they use or change the settings of the real server.
        if '--settings-file' not in options:
            own = ROOT / f'target/test-settings-{port}.json'
            own.unlink(missing_ok=True)
            options = (*options, '--settings-file', str(own))
        # Older programs do not know this option.
        if not exe:
            options = (*options, '--no-log')
            # Backups of test worlds are only made by the tests of backups.
            if '--backups' not in options:
                options = (*options, '--no-backups')
        if os.environ.get('VOXSPIRE_DATA'):
            options = (*options, '--data', os.environ['VOXSPIRE_DATA'])
        exe = exe or os.environ.get('VOXSPIRE_EXE') or ROOT / 'target/release/voxspire.exe'
        self.log = []
        self.p = tied(subprocess.Popen([str(exe), '--listen', f'127.0.0.1:{port}', '--login', 'none', *options], cwd=ROOT, stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf8'))
        for line in self.p.stdout:
            self.log.append(self.bare(line))
            if 'listening' in line:
                break
        else:
            raise SystemExit('server did not start: ' + '\n'.join(self.log))
        threading.Thread(target=lambda: [self.log.append(self.bare(l)) for l in self.p.stdout], daemon=True).start()

    @staticmethod
    def bare(line):
        """Without the time."""
        return re.sub(r'^\[\d\d:\d\d:\d\d\] (WARNING: )?', '', line.rstrip())

    def stop(self):
        """Asks for a clean stop, and only then ends the process this object started."""
        if self.p.poll() is None:
            try:
                self.p.stdin.write('stop\n'); self.p.stdin.flush()
                self.p.wait(60)
            except (subprocess.TimeoutExpired, OSError):
                self.p.kill()
                self.p.wait()

class Bot:
    def __init__(self, view=2, claims=False, opac=None, wait=60):
        """With `claims` it answers like Open Parties and Claims; `opac` is the mod itself, whose classes then check every packet."""
        java = next((ROOT / 'reference/tools/jdk25').iterdir()) / 'bin/java.exe'
        jars = [REF / 'unpacked/META-INF/versions/26.4.1/server-26.4.1.jar', *(REF / 'unpacked/META-INF/libraries').rglob('*.jar'), ROOT / 'target/suite-classes']
        if opac:
            jars.append(opac)
        self.p = tied(subprocess.Popen([str(java), '-XX:StackShadowPages=32', '-XX:+UnlockDiagnosticVMOptions', '-XX:-UseBASE64Intrinsics', '--enable-native-access=ALL-UNNAMED', '--sun-misc-unsafe-memory-access=allow', '-Dfile.encoding=UTF-8', f"-Dlenient={str(bool(os.environ.get('LENIENT'))).lower()}",
                                   '-Xmx1g', f'-Dview={view}', f'-Dclaims={str(claims).lower()}', f'-Dopac={str(bool(opac)).lower()}', '-cp', os.pathsep.join(map(str, jars)), str(ROOT / 'tools/oracle/Bot.java')], cwd=REF,
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding='utf8'))
        self.lines = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        while self.lines.get(timeout=wait) != 'ready':
            pass

    def _read(self):
        for l in self.p.stdout:
            if '/INFO]' not in l and '/WARN]' not in l:
                self.lines.put(l.rstrip('\n'))
        self.lines.put('bot ended')

    def ask(self, command, timeout=40):
        self.p.stdin.write(command + '\n'); self.p.stdin.flush()
        answer = self.lines.get(timeout=timeout)
        if answer.startswith(('FAILED', 'ERROR', 'bot ended')):
            raise AssertionError(f'{command!r}: {answer}')
        return answer

    def __call__(self, command, timeout=40):
        answer = self.ask(command, timeout)
        # New players appear somewhere near the spawn point. Tests on flat ground count from its middle.
        if command.startswith('until_chunks') and not getattr(self, 'placed', False):
            self.placed = True
            if self.ask('me').split()[1] == '-60.000':
                self.ask('cmd tp 0.5 -60 0.5')
                self.ask('wait 3')
        return answer

    def close(self):
        if self.p.poll() is None:
            self.p.stdin.close()
            try: self.p.wait(5)
            except subprocess.TimeoutExpired: self.p.kill()
