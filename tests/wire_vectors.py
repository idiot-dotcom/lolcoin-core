"""Сверка вывода теста wire_vectors с независимой сериализацией Devnet v1."""

from hashlib import sha256
from struct import pack
import sys


def digest(*parts):
    return sha256(b"".join(parts)).digest()


network = bytes([7]) * 32
output = pack(">QB32s", 5, 1, bytes([4]) * 32)
body = pack(">IBI32sII", 1, 0, 1, bytes([3]) * 32, 2, 1) + output
txid = digest(b"LOLCOIN/TX-BODY/V1", network, body)
message = b"LOLCOIN/TX-SIGN/V1" + network + txid + pack(">I", 0) + output
regular = body + bytes([6]) * 64
coinbase = pack(">IBQI", 1, 1, 101, 1) + output
altered = body + bytes([7]) + bytes([6]) * 63
a, b, c = [
    digest(b"LOLCOIN/BLOCK-TX-LEAF/V1", network, tx)
    for tx in (coinbase, regular, altered)
]
pair = digest(b"LOLCOIN/BLOCK-TX-NODE/V1", a, b)
triple = digest(b"LOLCOIN/BLOCK-TX-NODE/V1", pair, c)
expected = dict(body=body, txid=txid, message=message, regular=regular, coinbase=coinbase)
for n, tree in enumerate((b"", a, pair, triple)):
    expected[f"root{n}"] = digest(b"LOLCOIN/BLOCK-TX-ROOT/V1", pack(">I", n), tree)

# Синтетическое время 0, нулевой родитель, первый допустимый nonce.
for nonce in range(100_000):
    header = pack(">I32s32sQQ", 1, bytes(32), expected["root0"], 0, nonce)
    if digest(header)[0] == 0:
        expected["genesis"] = header
        expected["network"] = digest(header)
        break
else:
    raise SystemExit("Genesis nonce not found")

actual = {}
for line in sys.stdin:
    if line.startswith("VECTOR "):
        _, name, data = line.strip().split(" ", 2)
        if name in actual:
            raise SystemExit(f"duplicate vector {name}")
        actual[name] = bytes.fromhex(data.strip("[]").replace(",", ""))
if actual.keys() != expected.keys():
    raise SystemExit(f"unexpected or missing vectors {actual.keys() ^ expected.keys()}")
for name, reference in expected.items():
    if actual[name] != reference:
        raise SystemExit(f"wire mismatch {name}")
    print(f"PASS {name} {reference.hex()}")
