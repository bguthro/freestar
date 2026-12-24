# SPDX-License-Identifier: GPL-3.0-or-later
# Sends one method to the stock imager and prints what comes back. Runs on the scope (loopback needs no handshake):
#   python3 rpc.py <method> [params as JSON] [seconds to listen, default 2]
import json,socket,sys,time
m=sys.argv[1]; p=json.loads(sys.argv[2]) if len(sys.argv)>2 else None
wait=float(sys.argv[3]) if len(sys.argv)>3 else 2
s=socket.create_connection(("127.0.0.1",4700),timeout=10); s.settimeout(wait)
req={"id":1,"method":m}
if p is not None: req["params"]=p
s.sendall((json.dumps(req)+"\r\n").encode())
buf=b""; end=time.time()+wait
while time.time()<end:
    try: d=s.recv(65536)
    except socket.timeout: break
    if not d: break
    buf+=d
for l in buf.decode(errors="replace").split("\r\n"):
    if l.strip(): print(l[:1500])
