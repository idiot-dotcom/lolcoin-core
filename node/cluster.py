"""Private three-process libp2p lab, including loss of the seed."""
import json
import os
import pathlib
import queue
import re
import secrets
import subprocess
import sys
import tempfile
import threading
import time

exe = pathlib.Path("target/debug/lolcoin-node" + (".exe" if sys.platform == "win32" else "")).resolve()
start = str(int(time.time()) - 18000)
live = []
# Public test vector only. Never use as an operator payout address.
address = "loldev16adfsqvzky9t042tlmfujeq88g8wzuhnm2nzxfd0qgdx3ac82ydq2mkmrr"
genesis = "00bae9d78a77708065ab8901a948f05b7b88f9e523029918930f9fc41893c27a"
isolated = threading.Event()


class Peer:
    def __init__(self, port, seed=None, epoch=start, lan=None, payout=address, wallet=None):
        self.port = port
        self.ranges = []
        self.headers = []
        args = [exe, "--local-demo", str(port), str(port), epoch]
        if seed == "--closed":
            args[1] = "--devnet-v2"
            args.append(payout)
            if wallet:
                args = [exe, "--password-stdin", *args[1:], "--wallet", wallet, "0"]
        elif seed is not None:
            args.append(str(seed))
        if lan is not None:
            ip, network = lan
            assert wallet and os.getuid() != 0
            data = pathlib.Path(root, f"lan-{port}")
            data.mkdir(mode=0o700, exist_ok=True)
            source = pathlib.Path(root, wallet).resolve(strict=True)
            args = ["docker", "run", "--rm", "-i", "--network", network, "--ip", ip,
                    "--name", f"{network}-{port}", "--cap-drop=ALL", "--user", f"{os.getuid()}:{os.getgid()}",
                    "--security-opt=no-new-privileges", "--read-only", "--tmpfs", "/tmp:mode=1777",
                    "--mount", f"type=bind,src={exe},dst=/node,readonly",
                    "--mount", f"type=bind,src={data},dst=/data",
                    "--mount", f"type=bind,src={source},dst=/own.vault,readonly",
                    "ubuntu:24.04", "/node", "--password-stdin", "--devnet-v2",
                    "/data/chain", str(port), epoch, "auto", "--wallet", "/own.vault", "0",
                    "--lan", ip]
        self.proc = subprocess.Popen(args, cwd=root, text=True, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        live.append(self)
        if wallet:
            print(password, file=self.proc.stdin, flush=True)
        self.lines = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
        if lan is not None:
            assert self.expect("address ") == f"address {payout}"
        ready = self.expect("ready ")
        if lan is not None:
            assert f"/ip4/{ip}/tcp/{port} " in ready, ready
        self.peer_id = ready.split("peer=")[1]

    def read(self):
        for line in self.proc.stdout:
            if line.startswith("isolation peer="):
                isolated.set()
            self.lines.put(line.strip())
        self.lines.put(None)

    def expect(self, prefix):
        deadline = time.monotonic() + 50
        while time.monotonic() < deadline:
            line = self.lines.get(timeout=50)
            if line is None:
                raise AssertionError(f"{self.port} exited: {self.proc.poll()}")
            if line.startswith(prefix):
                return line
            if line.startswith("headers "):
                self.headers.append(line)
            if line.startswith("range "):
                self.ranges.append(tuple(map(int, re.findall(r"\d+", line))))
            print(self.port, line)
            if line.startswith("rejected"):
                raise AssertionError(line)
        raise TimeoutError(prefix)

    def command(self, cmd):
        print(cmd, file=self.proc.stdin, flush=True)
        line = self.expect("status ")
        fields = dict(re.findall(r"(\w+)=(\w+)", line))
        if cmd != "status":
            print(self.port, cmd, fields)
        return fields

    def wallet(self, cmd, prefix):
        print(cmd, file=self.proc.stdin, flush=True)
        line = self.expect(prefix)
        self.expect("status ")
        return line

    def activity(self, txid, depth, amount, tracked=False):
        while True:
            print("history 0", file=self.proc.stdin, flush=True)
            line = self.expect_any_history()
            if line.startswith("scanning "):
                self.expect("status ")
                continue
            if tracked:
                expected = f"confirmed {depth}" if depth else "pending"
                assert self.expect("tracked ") == "tracked " + expected
            row = self.expect("entry ")
            assert f"net={amount} depth={depth} id={txid}" in row, row
            self.expect("status ")
            return

    def expect_any_history(self):
        while True:
            line = self.lines.get(timeout=30)
            assert line is not None and not line.startswith("history-error"), line
            if line.startswith(("scanning ", "history ")):
                return line

    def block(self, height):
        return json.loads(self.wallet(f"block {height}", "block ")[6:])

    def balance(self, available, immature, reserved=0, pending=0):
        actual = self.wallet("balance", "balance ")
        assert actual == (f"balance available={available} immature={immature} "
                          f"reserved={reserved} pending={pending} unit=atoms"), actual

    def wait(self, **expected):
        deadline = time.monotonic() + 50
        while time.monotonic() < deadline:
            fields = self.command("status")
            if all(fields[k] == str(v) for k, v in expected.items()):
                print(self.port, "matched", fields)
                return fields
            time.sleep(0.25)
        raise AssertionError((self.port, expected, fields))

    def stop(self):
        print("quit", file=self.proc.stdin, flush=True)
        assert self.proc.wait(timeout=15) == 0
        live.remove(self)


password = secrets.token_hex(24)


def vault(cmd, *args, fail=False, pwd=password):
    lines = (pwd + "\n") * (2 if cmd == "create" else 1)
    result = subprocess.run([exe, "--password-stdin", "--wallet-" + cmd, *args],
                            cwd=root, input=lines, capture_output=True, text=True, timeout=60)
    assert pwd not in result.stdout + result.stderr
    if fail:
        assert result.returncode != 0 and "address " not in result.stdout
        return None
    assert result.returncode == 0, result.stderr
    assert result.stdout.startswith("address loldev1")
    return result.stdout.strip().split()[1]


def payments():
    sender = vault("create", "live.vault")
    child = vault("address", "live.vault", "1")
    recipient = vault("create", "recipient.vault")
    assert len({child, sender, recipient}) == 3
    assert vault("backup", "live.vault", "copy.vault") == sender
    vault("restore", "copy.vault", "lost.vault", pwd=password + "x", fail=True)
    assert not pathlib.Path(root, "lost.vault").exists()
    assert vault("restore", "copy.vault", "restored.vault") == sender
    assert vault("address", "restored.vault", "1") == child
    broken = pathlib.Path(root, "copy.vault")
    data = bytearray(broken.read_bytes())
    data[-1] ^= 1
    broken.write_bytes(data)
    vault("address", "copy.vault", "0", fail=True)
    print("PASS encrypted backup, restore, wrong password, authenticated corruption")

    a = Peer(39024, "--closed", payout="auto", wallet="restored.vault")
    b = Peer(39025, "--closed", payout=recipient)
    coin = 5_000_000_000
    origin = a.block(0)
    assert origin["network"] == origin["hash"] == genesis
    assert origin["reward_atoms"] == 0 and origin["txids"] == []
    a.wallet("block 1", "block-error unavailable")
    a.wallet("block -1", "block-error invalid arguments")
    a.command("mine 99")
    a.balance(0, 99 * coin)
    send = f"send {recipient} 100000000 1000"
    a.wallet(send, "wallet-error insufficient")
    a.command("mine 1")
    a.balance(coin, 99 * coin)
    for here, there in ((a, b), (b, a)):
        here.command(f"trust {there.peer_id}")
        here.command(f"remember {there.port} {there.peer_id}")
    b.wait(height=100, peers=1)
    # Keep an independent competing history with no copy of the payment.
    c = Peer(39026, "--closed", payout=sender)
    a.command(f"trust {c.peer_id}")
    c.command(f"trust {a.peer_id}")
    c.command(f"connect {a.port} {a.peer_id}")
    c.wait(height=100, peers=1)
    a.command(f"revoke {c.peer_id}")
    c.wait(peers=0)
    fork = c.command("mine 2")["tip"]
    submitted = a.wallet(send, "submitted ")
    assert re.fullmatch(r"submitted [0-9a-f]{64}", submitted)
    a.balance(0, 99 * coin, coin, coin - 100001000)
    a.wallet(send, "wallet-error insufficient")
    b.wait(pending=1)
    b.balance(0, 0, pending=100000000)
    b.wallet(send, "wallet-error wallet locked")
    tip = b.command("mine 1")["tip"]
    a.wait(height=101, tip=tip, pending=0)
    a.balance(2 * coin - 100001000, 98 * coin)
    b.balance(100000000, coin)
    txid = submitted.split()[1]
    a.activity(txid, 1, -100001000, tracked=True)
    b.activity(txid, 1, 100000000)
    paid = a.block(101)
    assert paid["hash"] == paid["tip"] == tip
    assert paid["previous"] == a.block(100)["hash"]
    assert paid["txids"] == [submitted.split()[1]] and paid["transfers"] == 1
    assert paid["reward_atoms"] == coin and paid["confirmations"] == 1
    a.wallet("block 101 1", "block-error unavailable")
    # The signed transfer must return to both pools on detachment.
    a.command(f"trust {c.peer_id}")
    a.command(f"connect {c.port} {c.peer_id}")
    a.wait(height=102, tip=fork, pending=1)
    b.wait(height=102, tip=fork, pending=1)
    b.balance(0, 0, pending=100000000)
    a.balance(2 * coin, 99 * coin, coin, coin - 100001000)
    a.activity(txid, 0, -100001000, tracked=True)
    replaced = a.block(101)
    assert replaced["hash"] != tip and replaced["confirmations"] == 2
    assert replaced["txids"] == [] and replaced["tip"] == fork
    confirmed = b.command("mine 1")["tip"]
    for peer in (a, c):
        peer.wait(height=103, tip=confirmed, pending=0)
    a.balance(4 * coin - 100001000, 98 * coin)
    b.balance(100000000, coin)
    c.stop()
    a.activity(txid, 1, -100001000, tracked=True)
    assert a.block(103)["txids"] == paid["txids"]
    print("PASS active block explorer tracks detachment and reconfirmation")
    print("PASS independent wallets, detached payment requeued and confirmed once")
    a.wallet("lock", "wallet locked")
    a.wallet(send, "wallet-error wallet locked")
    a.stop()
    b.stop()
    b = Peer(39025, "--closed", payout=recipient)
    b.balance(100000000, coin)
    b.stop()
    # The recipient can spend with its own file, independently of the sender.
    b = Peer(39025, "--closed", payout=recipient, wallet="recipient.vault")
    b.wallet(f"send {sender} 20000000 1000", "submitted ")
    b.balance(0, coin, 100000000, 79999000)
    b.command("mine 1")
    b.balance(79999000, 2 * coin)
    b.stop()
    print("PASS maturity, payment, change, reservation, relay, confirmation and restart")


def isolated_lan():
    network = "lolcoin-closed-ci"
    ips = ("10.77.31.2", "10.77.31.3")
    subprocess.run(["docker", "network", "create", "--internal",
                    "--subnet=10.77.31.0/24", network], check=True)
    try:
        sender = vault("create", "first.vault")
        recipient = vault("create", "second.vault")
        assert sender != recipient
        first = Peer(39022, lan=(ips[0], network), payout=sender, wallet="first.vault")
        second = Peer(39023, lan=(ips[1], network), payout=recipient, wallet="second.vault")
        coin = 5_000_000_000
        tip = first.command("mine 100")["tip"]
        for here, there, ip in ((first, second, ips[1]), (second, first, ips[0])):
            endpoint = f"{ip}:{there.port}"
            here.wallet(f"pair 10.77.32.2:{there.port} {there.peer_id}", "pair denied")
            here.wallet(f"pair {endpoint} {here.peer_id}", "pair denied")
            here.wallet(f"pair {endpoint} {there.peer_id}", f"paired {endpoint} ")
            here.wallet(f"pair {ip}:39030 {there.peer_id}", "pair denied")
        # Interrupt initial sync after publication of the first verified page.
        assert second.expect("range ") == "range base=0 end=32 local=32"
        identities = first.peer_id, second.peer_id
        second.stop()
        first.stop()
        second = Peer(39023, lan=(ips[1], network), payout=recipient, wallet="second.vault")
        partial = second.wait(peers=0)
        height = int(partial["height"])
        assert height in (32, 64, 96), partial
        first = Peer(39022, lan=(ips[0], network), payout=sender, wallet="first.vault")
        assert (first.peer_id, second.peer_id) == identities
        second.wait(height=100, tip=tip, utxos=100, peers=1)
        assert second.ranges[0][0] == height, second.ranges
        print(f"PASS private IPv4 pinned redial resumed at {height} after both nodes restarted")
        first.balance(coin, 99 * coin)
        first.wallet(f"send {recipient} 100000000 1000", "submitted ")
        second.wait(pending=1)
        second.balance(0, 0, pending=100000000)
        confirmed = second.command("mine 1")["tip"]
        first.wait(height=101, tip=confirmed, pending=0)
        second.balance(100000000, coin)
        second.wallet(f"send {sender} 20000000 1000", "submitted ")
        first.wait(pending=1)
        returned = first.command("mine 1")["tip"]
        second.wait(height=102, tip=returned, pending=0)
        first.balance(3 * coin - 80001000, 98 * coin)
        second.balance(79999000, coin)
        print("PASS private IPv4 wallets exchanged 1 and 0.2 LOL at matching tips")
        second.command(f"revoke {first.peer_id}")
        first.wait(peers=0)
        second.wait(peers=0)
        second.stop()
        first.stop()
        print("PASS isolated private IPv4 peers, closed v2 mining, sync and revocation")
    finally:
        for port in (39022, 39023):
            subprocess.run(["docker", "rm", "-f", f"{network}-{port}"],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["docker", "network", "rm", network], check=True)


with tempfile.TemporaryDirectory() as root:
    try:
        if sys.argv[1:] == ["--lan"]:
            isolated_lan()
            sys.exit(0)
        a = Peer(39000)
        initial = a.command("mine 100")
        assert initial["height"] == "100"
        # Same transport, different lab. Neither side should exchange state.
        wrong = Peer(39003, 39000, str(int(start) - 1))
        assert isolated.wait(20), "expected a mismatched lab disconnect"
        wrong.wait(height=0, pending=0, peers=0)
        wrong.stop()
        a.wait(height=100, tip=initial["tip"], peers=0)
        print("PASS different start rejected, state unchanged, slot released")
        b = Peer(39001, 39000)
        c = Peer(39002, 39001)
        for n in (a, b, c):
            n.wait(peers=2, height=100, tip=initial["tip"])
        # A new peer must advance by bounded pages, not one full-history reply.
        assert [(base, end) for base, end, _ in b.ranges] == [
            (0, 32), (32, 64), (64, 96), (96, 100)
        ], b.ranges
        assert a.command("pay 39002")["pending"] == "1"
        b.wait(pending=1)
        c.wait(pending=1)
        confirmed = b.command("mine 1")
        for n in (a, c):
            n.wait(tip=confirmed["tip"], height=101, pending=0)
        b.stop()
        # A and C discovered each other via B. Payment must travel without B.
        assert c.command("pay 39000")["pending"] == "1"
        a.wait(pending=1, peers=1)
        final = a.command("mine 1")
        c.wait(height=102, tip=final["tip"], pending=0)
        b = Peer(39001, 39000)
        for n in (a, b, c):
            n.wait(peers=2, height=102, pending=0, tip=final["tip"], utxos=final["utxos"])
        assert b.ranges == [(101, 102, 102)], b.ranges
        print("PASS discovery, two signed transfers, seed loss, one-block catch-up")
        for n in (a, b, c):
            n.stop()

        # More than one window of competing headers. Equal work must not
        # trigger a body download. One extra block then breaks the tie.
        a = Peer(39000)
        b = Peer(39001)
        for peer in (a, b):
            peer.command("mine 100")
            assert peer.command("mine 30")["height"] == "232"
        b.stop()
        b = Peer(39001, 39000)
        skipped = b.expect("headers ")
        assert skipped.endswith("end=232 skip"), skipped
        b.wait(height=232)
        assert not b.ranges
        assert b.wallet("forks", "forks ") == "forks count=1 limit=8"
        # A fresh Noise identity can extend the same verified branch.
        old_peer = a.peer_id
        a.stop()
        b.wait(peers=0)
        b.stop()
        cache = pathlib.Path(root, "39001", "forks-v1.bin")
        snapshot = cache.read_bytes()
        assert snapshot.startswith(b"LOLFRK01")
        wrong_network = snapshot[:8] + bytes([snapshot[8] ^ 1]) + snapshot[9:]
        broken = snapshot[:-1] + bytes([snapshot[-1] ^ 1])
        for invalid in (broken, wrong_network, snapshot[:-1], snapshot + b"x"):
            cache.write_bytes(invalid)
            b = Peer(39001)
            b.wait(height=232, peers=0)
            assert b.wallet("forks", "forks ") == "forks count=0 limit=8"
            b.stop()
        print("PASS damaged, foreign, truncated and trailing fork data discarded")
        cache.write_bytes(snapshot)
        b = Peer(39001, 39000)
        assert b.wallet("forks", "forks ") == "forks count=1 limit=8"
        a = Peer(39000)
        assert a.peer_id != old_peer
        winner = a.command("mine 1")
        assert b.expect("resume ") == "resume height=232 reused=130"
        b.wait(height=233, tip=winner["tip"], pending=0)
        assert any(line.endswith("end=233 fetch") for line in b.headers)
        assert len(b.ranges) == 1, b.ranges
        base, end, height = b.ranges[0]
        assert base == 102 and end == height == 233
        assert b.wallet("forks", "forks ") == "forks count=0 limit=8"
        print("PASS 130 indexed headers reused after restart and peer replacement, exact fork at 102")
        b.stop()
        cache.write_bytes(snapshot)
        b = Peer(39001)
        assert b.wallet("forks", "forks ") == "forks count=0 limit=8"
        b.wait(height=233, tip=winner["tip"], peers=0)
        print("PASS multi-page fork, atomic publication and durable restart")
        b.stop()
        # A short local fork can switch at a verified heavier window,
        # then catch up normally without staging the entire remote suffix.
        c = Peer(39002)
        assert c.command("mine 1")["height"] == "103"
        c.stop()
        c = Peer(39002, 39000)
        c.wait(height=233, tip=winner["tip"])
        base, end, height = c.ranges[0]
        assert base == 102 and 103 < end == height < 233, c.ranges
        assert c.ranges[1] == (end, 233, 233), c.ranges
        print("PASS heavier window switched before remote tip, then extended")
        c.stop()
        a.stop()

        # Paired mode starts empty and never discovers a third party.
        x = Peer(39010, "--paired")
        y = Peer(39011, "--paired")
        tip = x.command("mine 2")["tip"]
        x.command(f"trust {y.peer_id}")
        y.command(f"trust {x.peer_id}")
        y.command(f"connect {x.port} {x.peer_id}")
        y.wait(height=2, tip=tip, peers=1)
        y.command(f"revoke {x.peer_id}")
        x.wait(peers=0)
        y.wait(peers=0)
        old = y.peer_id
        y.stop()
        newer = x.command("mine 1")["tip"]

        # Same directory and port, new Noise identity. X still trusts only old.
        y = Peer(39011, "--paired")
        assert y.peer_id != old
        y.command(f"trust {x.peer_id}")
        y.command(f"connect {x.port} {x.peer_id}")
        x.expect("inbound-denied ")
        y.wait(height=2, tip=tip, peers=0)
        x.command(f"revoke {old}")
        x.command(f"trust {y.peer_id}")
        x.command(f"connect {y.port} {y.peer_id}")
        y.wait(height=3, tip=newer, peers=1)
        print("PASS paired sync, revocation, changed identity refused and re-paired")
        x.stop()
        y.stop()

        # A saved pin survives both restarts. No CLI dial or discovery.
        left = Peer(39020, "--closed")
        right = Peer(39021, "--closed")
        left.wait(height=0, tip=genesis, utxos=0)
        ids = left.peer_id, right.peer_id
        for here, there in ((left, right), (right, left)):
            here.command(f"trust {there.peer_id}")
            here.command(f"remember {there.port} {there.peer_id}")
        left.wait(peers=1)
        right.stop()
        left.wait(peers=0)
        last = left.command("mine 2")["tip"]
        left.stop()
        left = Peer(39020, "--closed")
        right = Peer(39021, "--closed")
        assert (left.peer_id, right.peer_id) == ids
        right.wait(height=2, tip=last, peers=1)
        left.command(f"revoke {right.peer_id}")
        right.wait(peers=0)
        left.stop()
        right.stop()
        left = Peer(39020, "--closed")
        right = Peer(39021, "--closed")
        left.expect("inbound-denied ")
        left.wait(peers=0)
        right.stop()
        left.stop()

        for args in (["--local-demo", "39020", "39020", start],
                     ["--devnet-v2", "39000", "39000", start, address]):
            result = subprocess.run([exe, *args], cwd=root, capture_output=True,
                                    text=True, timeout=15)
            assert result.returncode != 0 and "ready " not in result.stdout
        # A copied start marker must not bypass the journal's network check.
        lab = pathlib.Path(root, "39000")
        (lab / "closed-v2-start").write_bytes((lab / "lab-start").read_bytes())
        result = subprocess.run([exe, "--devnet-v2", "39000", "39000", start, address],
                                cwd=root, capture_output=True, text=True, timeout=15)
        assert result.returncode != 0 and "Inconsistent" in result.stderr, result
        original = Peer(39000)
        original.wait(height=233, tip=winner["tip"])
        original.stop()
        print("PASS isolated genesis, database markers and cross-network journal refusal")

        # Never silently generate a new key for an incomplete profile.
        key = pathlib.Path(root, "39020", "local-transport", "identity.pb")
        if sys.platform != "win32":
            assert key.stat().st_mode & 0o077 == 0
        key.write_bytes(b"invalid")
        result = subprocess.run([exe, "--devnet-v2", "39020", "39020", start, address],
                                cwd=root, capture_output=True, text=True, timeout=15)
        assert result.returncode != 0 and "invalid transport key" in result.stderr
        assert key.read_bytes() == b"invalid"
        print("PASS persistent identities, pinned redial, durable revocation, corrupt key refusal")
        payments()
    finally:
        for n in live.copy():
            if n.proc.poll() is None:
                n.proc.kill()
            n.proc.wait(timeout=10)
