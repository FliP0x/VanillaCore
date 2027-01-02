"""Stands in for Mojang's session server in tests, with its list of addresses at `url`. The access token of an account is its name, and `down` makes it fail."""
import http.server, json, threading, urllib.parse, uuid

# The real game does not start if a part is missing.
LIST = {'authentication': 'getPublicKeys loginXbox', 'session': 'getProfileById verify join', 'player': 'updatePresence sendReport getAttributes getFriends getCertificates updateAttributes updateFriends getBlocklist',
        'profiles': 'getManyByName getByName getTexture', 'telemetry': 'sendEvents', 'signaling': 'getConfiguration connect'}

class Sessions:
    def __init__(self, accounts, port=0):
        self.accounts, self.joined, self.down, self.asked = {n.lower(): (n, i) for n, i in accounts.items()}, {}, False, 0
        me = self
        class H(http.server.BaseHTTPRequestHandler):
            def reply(self, code, body=None):
                b = b'' if body is None else json.dumps(body).encode()
                self.send_response(code); self.send_header('Content-Length', str(len(b))); self.end_headers(); self.wfile.write(b)
            def do_POST(self):
                body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
                if self.path != '/join':
                    return self.reply(204)
                b = json.loads(body)
                if b['accessToken'].lower() in me.accounts:
                    me.joined[b['serverId']] = b['accessToken'].lower()
                    return self.reply(204)
                self.reply(403, {'error': 'ForbiddenOperationException'})
            def do_GET(self):
                me.asked += 1
                if self.path.startswith('/list/name/'):
                    me.asked -= 1
                    n = me.accounts.get(self.path[11:].lower())
                    return self.reply(503) if me.down else self.reply(200, {'id': uuid.UUID(n[1]).hex, 'name': n[0]}) if n else self.reply(404, {'errorMessage': 'no profile'})
                if self.path == '/list':
                    me.asked -= 1
                    return self.reply(200, {'environment': 'test', 'product': 'minecraft', 'discovery': {k: {'endpoints': {e: {'uri': me.base + '/' + e, 'validUris': [me.base + '/']} for e in l.split()}} for k, l in LIST.items()}})
                u = urllib.parse.urlparse(self.path); q = dict(urllib.parse.parse_qsl(u.query))
                if me.down:
                    return self.reply(503)
                n = q.get('username', '').lower()
                if u.path != '/verify' or me.joined.get(q.get('serverId')) != n:
                    return self.reply(204)
                name, i = me.accounts[n]
                self.reply(200, {'id': uuid.UUID(i).hex, 'name': name, 'properties': [{'name': 'textures', 'value': 'c2tpbg==' , 'signature': 'c2ln'}]})
            def log_message(self, *a): pass
        self.http = http.server.ThreadingHTTPServer(('127.0.0.1', port), H)
        self.base = f'http://127.0.0.1:{self.http.server_port}'
        self.url = self.base + '/list'
        threading.Thread(target=self.http.serve_forever, daemon=True).start()
