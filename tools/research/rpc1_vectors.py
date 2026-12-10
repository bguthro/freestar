"""Print rpc1 known-answer vectors for daemons/seestar-crypto. Usage: rpc1_vectors.py <dir holding rpc_crypto.py>.
rpc_crypto.py is seestar_alp's client side of the protocol (device/rpc_crypto.py); it is imported from the given directory,
never copied into this repo. Needs the `cryptography` package. Not run in CI.

The secret is bytes 0..47, a test value only. Prints three lines:
  1. client-to-device encrypt of MSG at counter 1
  2. the same at counter 2
  3. device-to-client encrypt of REPLY at counter 1 (the session's send and receive keys swapped)"""
import sys

sys.path.insert(0, sys.argv[1])
from rpc_crypto import RpcSession  # noqa: E402

SECRET = bytes(range(48))
MSG = '{"id":1,"method":"get_device_state"}'
REPLY = '{"id":1,"result":0}'

client = RpcSession(SECRET)
print(client.encrypt(MSG))
print(client.encrypt(MSG))

device = RpcSession(SECRET)
device._send, device._recv = device._recv, device._send  # each key tuple carries its direction byte
print(device.encrypt(REPLY))
