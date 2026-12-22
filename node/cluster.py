"""Private three-process libp2p lab, including loss of the seed."""
import pathlib
import queue
import re
import subprocess
import sys
import tempfile
import threading
import time

exe = pathlib.Path("target/debug/lolcoin-node" + (".exe" if sys.platform == "win32" else "")).resolve()
start = str(int(time.time()) - 9000)
live = []
# Public test vector only. Never use as an operator payout address.
address = "loldev16adfsqvzky9t042tlmfujeq88g8wzuhnm2nzxfd0qgdx3ac82ydq2mkmrr"
genesis = "00bae9d78a77708065ab8901a948f05b7b88f9e523029918930f9fc41893c27a"
isolated = threading.Event()


class Peer:
    def __init__(self, port, seed=None, epoch=start, lan=None):
        self.port = port
        self.ranges = []
        args = [exe, "--local-demo", str(port), str(port), epoch]
        if seed == "--closed":
            args[1] = "--devnet-v2"
            args.append(address)
        elif seed is not None:
            args.append(str(seed))
        if lan is not None:
            ip, network = lan
            args = ["docker", "run", "--rm", "-i", "--network", network, "--ip", ip,
                    "--name", f"{network}-{port}", "--cap-drop=ALL", "--user", "1000:1000",
                    "--security-opt=no-new-privileges", "--read-only", "--tmpfs", "/tmp:mode=1777",
                    "--mount", f"type=bind,src={exe},dst=/node,readonly",
                    "ubuntu:24.04", "/node", "--devnet-v2", "/tmp/chain", str(port),
                    epoch, address, "--lan", ip]
        self.proc = subprocess.Popen(args, cwd=root, text=True, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        live.append(self)
        self.lines = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()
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


def isolated_lan():
    network = "lolcoin-closed-ci"
    ips = ("10.77.31.2", "10.77.31.3")
    subprocess.run(["docker", "network", "create", "--internal",
                    "--subnet=10.77.31.0/24", network], check=True)
    try:
        first = Peer(39022, lan=(ips[0], network))
        second = Peer(39023, lan=(ips[1], network))
        tip = first.command("mine 3")["tip"]
        for here, there, ip in ((first, second, ips[1]), (second, first, ips[0])):
            here.command(f"trust {there.peer_id}")
            here.command(f"remember {ip}:{there.port} {there.peer_id}")
        second.wait(height=3, tip=tip, utxos=3, peers=1)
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

        # Split at 102. A and B independently mine 36 and 35 blocks.
        a = Peer(39000)
        b = Peer(39001)
        winner = a.command("mine 36")
        loser = b.command("mine 35")
        assert winner["height"] == "138" and loser["height"] == "137"
        b.stop()
        b = Peer(39001, 39000)
        b.wait(height=138, tip=winner["tip"], pending=0)
        assert len(b.ranges) == 1, b.ranges
        base, end, height = b.ranges[0]
        assert 0 < base <= 102 and end == height == 138 and end - base > 32
        b.stop()
        b = Peer(39001)
        b.wait(height=138, tip=winner["tip"], peers=0)
        print("PASS multi-page fork, atomic publication and durable restart")
        a.stop()
        b.stop()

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
        original.wait(height=138, tip=winner["tip"])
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
    finally:
        for n in live.copy():
            if n.proc.poll() is None:
                n.proc.kill()
            n.proc.wait(timeout=10)
