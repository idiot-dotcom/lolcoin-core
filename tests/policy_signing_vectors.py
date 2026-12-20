"""Независимые бинарные векторы для двух входов POLICY-SIGN/DRAFT1."""

from hashlib import sha256
from pathlib import Path
from struct import pack
from subprocess import check_output
from tempfile import TemporaryDirectory
import sys


def key_pair(seed):
    # Фиксированные тестовые ключи Ed25519 в PKCS#8.
    der = bytes.fromhex("302e020100300506032b657004220420") + bytes([seed]) * 32
    public = check_output(
        ["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"],
        input=der,
    )
    if len(public) != 44:
        raise ValueError("unexpected Ed25519 SPKI length")
    return public[-32:], der


keys = sorted(key_pair(i) for i in (1, 2, 3))


def output(amount, threshold, height, mtp):
    condition = pack(">BBBQQ", 1, threshold, 3, height, mtp)
    condition += b"".join(public for public, _ in keys)
    return pack(">QI", amount, len(condition)) + condition


body = pack(">I", 2)
body += bytes([9]) * 32 + pack(">I", 0) + output(50, 2, 101, 6000)
body += bytes([9]) * 32 + pack(">I", 1) + output(2**40, 1, 1, 2)
body += pack(">I", 2)
body += output(2**40 + 10, 3, 258, 2**64 - 1)
body += output(39, 2, 101, 6000)
digest = sha256(b"LOLCOIN/POLICY-BODY/DRAFT1" + bytes([7]) * 32 + body).digest()

with TemporaryDirectory() as folder:
    path = Path(folder) / "message"
    for index, participants in enumerate(((0, 2), (1,))):
        message = b"LOLCOIN/POLICY-SIGN/DRAFT1" + digest + pack(">I", index)
        path.write_bytes(message)
        sys.stdout.buffer.write(message)
        for signer in participants:
            signature = check_output(
                [
                    "openssl", "pkeyutl", "-sign", "-rawin", "-inkey",
                    "/dev/stdin", "-keyform", "DER", "-in", str(path),
                ],
                input=keys[signer][1],
            )
            sys.stdout.buffer.write(signature)
