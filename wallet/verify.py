"""Check the proposed vector independently of the Rust header encoder."""
import hashlib
import struct
import sys

lines = dict(line.strip().split("=", 1) for line in sys.stdin)
header = bytes.fromhex(lines["header"].strip("[]").replace(",", " "))
digest = bytes.fromhex(lines["hash"].strip("[]").replace(",", " "))
root = bytes.fromhex("ca072f40d7306991e52ea3fc8962580c8e6c6668e9b8f6d0228f5a6789e59c70")
expected = struct.pack(">I32s32sQQ", 2, bytes(32), root, 0, 258)
assert len(header) == 84 and expected == header
assert int(lines["nonce"]) == 258
assert digest.hex() == "00bae9d78a77708065ab8901a948f05b7b88f9e523029918930f9fc41893c27a"
assert hashlib.sha256(expected).digest() == digest
print("Candidate verified, no activation")
