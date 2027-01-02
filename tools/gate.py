"""What plugins of others are tested with: they reach only where libraries are, and Paper itself runs them to compare."""
import functools, http.server, os, pathlib, shutil, socket, subprocess, sys, threading, urllib.error, urllib.request
from bot import tied
ROOT = pathlib.Path(__file__).resolve().parent.parent
# The only way out leads to where libraries are.
OPEN = ('repo1.maven.org', 'repo.maven.apache.org', 'libraries.minecraft.net', 'libraries.luckperms.net', 'maven-central.storage-download.googleapis.com', 'maven-central-eu.storage-download.googleapis.com', 'repo.papermc.io', 'maven.maxhenkel.de', 'repo.nightexpressdev.com', 'repo.fancyinnovations.com', 'repo.fancyplugins.de'); asked = set()
def join(o, c):
    def pump(a, b):
        try:
            while d := a.recv(65536): b.sendall(d)
        except OSError: pass
        for x in (a, b):
            try: x.shutdown(socket.SHUT_RDWR)
            except OSError: pass
    threading.Thread(target=pump, args=(o, c), daemon=True).start(); pump(c, o)
def way_out(c):
    try:
        head = b''
        while b'\r\n\r\n' not in head: head += (d := c.recv(4096)) or b'\r\n\r\n'
        w = head.split()[:2]; host, _, p = w[1].decode().partition(':')
        if w[0] != b'CONNECT' or p != '443' or host not in OPEN: asked.add(host); c.sendall(b'HTTP/1.1 403 No\r\n\r\n'); return c.close()
        o = socket.create_connection((host, 443), 10); c.sendall(b'HTTP/1.1 200 OK\r\n\r\n')
        join(o, c)
    except Exception: c.close()
# Paper's own way of getting libraries knows only this older kind of way out, and says no names, just numbers.
def old_way_out(c):
    try:
        n = c.recv(2)[1]; c.recv(n); c.sendall(b'\x05\x00'); h = c.recv(4); k = h[3]
        host = '.'.join(map(str, c.recv(4))) if k == 1 else c.recv(c.recv(1)[0]).decode() if k == 3 else (c.recv(16), '')[1]; p = int.from_bytes(c.recv(2), 'big')
        good = p == 443 and (host in OPEN or any(host == a[4][0] for o in OPEN for a in addresses(o)))
        if not good: asked.add(host); c.sendall(b'\x05\x02\x00\x01' + bytes(6)); return c.close()
        o = socket.create_connection((host, 443), 10); c.sendall(b'\x05\x00\x00\x01' + bytes(6)); join(o, c)
    except Exception: c.close()
@functools.lru_cache(None)
def addresses(host):
    try: return socket.getaddrinfo(host, 443, socket.AF_INET)
    except OSError: return []
old = socket.create_server(('127.0.0.1', 0)); threading.Thread(target=lambda: [threading.Thread(target=old_way_out, args=(old.accept()[0],), daemon=True).start() for _ in iter(int, 1)], daemon=True).start()
gate = socket.create_server(('127.0.0.1', 0)); threading.Thread(target=lambda: [threading.Thread(target=way_out, args=(gate.accept()[0],), daemon=True).start() for _ in iter(int, 1)], daemon=True).start()
way = gate.getsockname()[1]; os.environ['JAVA_TOOL_OPTIONS'] = ' '.join(f'-D{p}.proxyHost=127.0.0.1 -D{p}.proxyPort={way}' for p in ('http', 'https')) + ' -DsocksProxyHost=127.0.0.1 -DsocksProxyPort=' + str(old.getsockname()[1]) + ' -DsocksNonProxyHosts=127.0.0.1 -Dhttp.nonProxyHosts= -Dbstats.relocatecheck=false'
# What Paper uses to get libraries does not ask for the way out. It may say where they are, so it gets a door that leads to Maven Central only.
class Door(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        try:
            with urllib.request.build_opener(urllib.request.ProxyHandler({})).open('https://repo1.maven.org/maven2' + self.path, timeout=60) as r: d = r.read(); n = 200
        except urllib.error.HTTPError as e: d, n = b'', e.code
        except Exception: d, n = b'', 502
        self.send_response(n); self.send_header('Content-Length', str(len(d))); self.end_headers(); self.wfile.write(d)
    def log_message(self, *a): pass
door = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Door); threading.Thread(target=door.serve_forever, daemon=True).start()
os.environ['PAPER_DEFAULT_CENTRAL_REPOSITORY'] = f'http://127.0.0.1:{door.server_port}'
class Paper:
    def __init__(self, port, home, paper):
        for x in ('libraries', 'versions', 'cache'):
            if not (home / x).exists(): shutil.copytree(pathlib.Path(paper) / x, home / x)
        (home / 'eula.txt').write_text('eula=true\n'); (home / 'plugins/bStats').mkdir(exist_ok=True); (home / 'plugins/bStats/config.yml').write_text('enabled: false\n')
        (home / 'server.properties').write_text(f'server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nwhite-list=false\nenforce-whitelist=false\ndifficulty=peaceful\ngamemode=creative\nspawn-protection=0\nlevel-type=minecraft\\:flat\ngenerate-structures=false\nview-distance=4\nsimulation-distance=4\nenable-status=false\nmax-players=5\n')
        self.log = []; self.up = threading.Event()
        self.p = subprocess.Popen([(ROOT / 'target/light/java.txt').read_text().strip(), '-Xms128M', '-Xmx1500M', '-jar', os.environ['PAPERJAR'], 'nogui'], cwd=home, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, encoding='utf8', errors='replace', creationflags=0x08000000)
        threading.Thread(target=self.read, daemon=True).start()
        if not self.up.wait(150) or self.p.poll() is not None: self.stop(); raise Exception('Paper did not start')
        self.say('op Bob')
    def read(self):
        for l in self.p.stdout:
            self.log.append(l.rstrip())
            if 'Done (' in l: self.up.set()
        self.up.set()
    def say(self, t): self.p.stdin.write(t + '\n'); self.p.stdin.flush()
    def stop(self):
        if self.p.poll() is None:
            self.say('stop')
            try: self.p.wait(60)
            except subprocess.TimeoutExpired: self.p.kill()
