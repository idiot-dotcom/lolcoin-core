"""Build the draft height-106 block independently of the Rust codec (Linux CI)."""

from hashlib import sha256
from pathlib import Path
from struct import pack
from subprocess import check_output
import sys
from tempfile import TemporaryDirectory


SUBSIDY = 50 * 10**8


def digest(data):
    return sha256(data).digest()


def u32(value):
    return pack(">I", value)


def frame(data):
    return u32(len(data)) + data


def mine(version, previous, root, height):
    # Exact 60-second spacing keeps ASERT at the initial 00ff...ff target.
    prefix = pack(">I32s32sQ", version, previous, root, 60 * height)
    for nonce in range(100_000):
        header = prefix + pack(">Q", nonce)
        if digest(header)[0] == 0:
            return header
    raise RuntimeError("test nonce budget exhausted")


ROOT = b"LOLCOIN/BLOCK-TX-ROOT/V1"
genesis = mine(1, bytes(32), digest(ROOT + u32(0)), 0)
network = digest(genesis)


def merkle(records):
    level = [digest(b"LOLCOIN/BLOCK-TX-LEAF/V1" + network + tx) for tx in records]
    while len(level) > 1:
        # An unpaired leaf moves up unchanged.
        pairs = [
            digest(b"LOLCOIN/BLOCK-TX-NODE/V1" + level[i] + level[i + 1])
            for i in range(0, len(level) - 1, 2)
        ]
        if len(level) % 2:
            pairs.append(level[-1])
        level = pairs
    return digest(ROOT + u32(len(records)) + level[0])


def key_pair(seed):
    # Deterministic Ed25519 fixture, never a wallet key.
    der = bytes.fromhex("302e020100300506032b657004220420") + bytes([seed]) * 32
    spki = check_output(
        ["openssl", "pkey", "-inform", "DER", "-pubout", "-outform", "DER"],
        input=der,
    )
    if len(spki) != 44:
        raise ValueError("unexpected public key length")
    return spki[-32:], der


keys = sorted(key_pair(i) for i in (1, 2, 3))
condition = pack(">BBBQQ", 1, 2, 3, 101, 6000) + b"".join(k for k, _ in keys)


def reward(height, fees=0):
    return pack(">IBQQ", 2, 1, height, SUBSIDY + fees) + condition


def output(amount):
    return pack(">Q", amount) + frame(condition)


def spend(source_id, amount, fee, participants):
    point = source_id + u32(0)
    outputs = u32(1) + output(amount - fee)
    unsigned = pack(">IBI", 2, 0, 1) + point + outputs
    txid = digest(b"LOLCOIN/TX-BODY/V2" + network + unsigned)
    body = u32(1) + point + output(amount) + outputs
    commitment = digest(b"LOLCOIN/POLICY-BODY/DRAFT1" + network + body)
    message = b"LOLCOIN/POLICY-SIGN/DRAFT1" + commitment + u32(0)
    proofs = bytes([len(participants)])
    with TemporaryDirectory() as folder:
        path = Path(folder) / "message"
        path.write_bytes(message)
        for index in participants:
            signature = check_output(
                ["openssl", "pkeyutl", "-sign", "-rawin", "-inkey",
                 "/dev/stdin", "-keyform", "DER", "-in", str(path)],
                input=keys[index][1],
            )
            proofs += bytes([index]) + signature
    return txid, unsigned + proofs


previous = network
for height in range(1, 106):
    previous = digest(mine(2, previous, merkle([reward(height)]), height))

first = digest(b"LOLCOIN/COINBASE/V2/DRAFT1" + network + reward(1))
link, parent = spend(first, SUBSIDY, 7, (0, 2))
final_id, child = spend(link, SUBSIDY - 7, 5, (1, 2))
records = [reward(106, 12), parent, child]
block = mine(2, previous, merkle(records), 106) + b"".join(map(frame, records))
sys.stdout.buffer.write(final_id + block)
