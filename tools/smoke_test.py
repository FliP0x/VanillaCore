import socket, struct, json, sys, time
from bot import Server, Bot
s = Server(25599)
try:
    # Server list ping, written by hand to cover the uncompressed status path.
    c = socket.create_connection(('127.0.0.1', 25599), 5)
    c.sendall(bytes([16, 0]) + b'\x89\x06' + b'\x09localhost' + b'\x63\xdf' + b'\x01' + b'\x01\x00')
    time.sleep(0.3); print('status', c.recv(4000)[5:120]); c.close()
    b = Bot()
    for how in ['', ' full']:
        print(b('join 25599 Tester' + how)); print(b('until_chunks 250')); print(b('wait 30')); print(b('me')); print(b('block 0 -61 0'), b('block 5 -64 5'), b('block 0 -60 0'))
        print(b('move 100 -60 40')); b('wait 40'); print(b('until_chunks 250')); print(b('chat')); print(b('counts')); print(b('leave'))
finally:
    s.stop(); print('\n'.join(s.log))
