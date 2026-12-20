"""Exercise two independent RocksDB directories through the actual CLI."""
import pathlib
import re
import subprocess
import sys
import tempfile
import time

binary = pathlib.Path("target/release/lolcoin-node" + (".exe" if sys.platform == "win32" else "")).resolve()
start = str(int(time.time()) - 9000)


def run(name, *commands, ok=True):
    result = subprocess.run(
        [binary, "--local-demo", name, name, start],
        input="\n".join([*commands, "quit", ""]),
        capture_output=True, text=True, cwd=root, timeout=60,
    )
    assert (result.returncode == 0) == ok, (result.stdout, result.stderr)
    print(result.stdout, result.stderr)
    return re.findall(r"height=(\d+) tip=([0-9a-f]{64}) utxos=(\d+) pending=(\d+)", result.stdout)


with tempfile.TemporaryDirectory() as root:
    a = run("1", "mine 100", "pay 2", "mine 1", "export a.bin")
    initial, mined, queued, confirmed, exported = a
    assert initial[0] == "0" and mined[0] == "100"
    assert queued[-1] == "1" and queued[1] == mined[1]
    assert confirmed[0] == "101" and confirmed[-1] == "0" and exported == confirmed
    b = run("2", "import a.bin", "pay 1", "mine 1", "export b.bin")
    _, imported, queued, confirmed, exported = b
    assert imported == a[-1] and queued[-1] == "1"
    assert confirmed[0] == "102" and confirmed[-1] == "0" and exported == confirmed
    assert run("1", "import b.bin")[-1] == b[-1]
    damaged = pathlib.Path(root, "broken.bin")
    damaged.write_bytes(pathlib.Path(root, "b.bin").read_bytes()[:-1])
    run("1", "import broken.bin", ok=False)
    assert run("1")[-1] == b[-1]
    print("CLI transfer, change of owner, restart and failed import OK")
