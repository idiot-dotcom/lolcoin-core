import os
from pathlib import Path
import queue
import subprocess
import sys
import tempfile
import time
import unittest

from devnet_gui import atoms, lol, pair_target, private_ip, port, password_bytes, parse_fields, NodeSession

class Validation(unittest.TestCase):
    def test_amount(self):
        self.assertEqual(atoms("1.00000001"), 100000001)
        self.assertEqual(atoms("0.00001"), 1000)
        self.assertEqual(lol(20_000_000), "0.20000000")
        for value in ("-1", "1e2", "0.000000001", "NaN", "1\n2", "99999999999999999999"):
            with self.assertRaises(ValueError):
                atoms(value)

    def test_private_pair(self):
        self.assertEqual(pair_target("192.168.1.2:39023", "192.168.1.1"), "192.168.1.2:39023")
        self.assertEqual(pair_target("39023", ""), "39023")
        for value in ("8.8.8.8", "127.0.0.1", "192.168.1.255", "192.0.2.1"):
            with self.assertRaises(ValueError):
                private_ip(value)
        for value in ("192.168.2.2:39023", "192.168.1.1:39023", "192.168.1.2:80"):
            with self.assertRaises(ValueError):
                pair_target(value, "192.168.1.1")
        with self.assertRaises(ValueError):
            port("39022\n")

    def test_password_and_fields(self):
        self.assertEqual(password_bytes("test-only-123"), b"test-only-123\n")
        with self.assertRaises(ValueError):
            password_bytes("hello\nworld123")
        self.assertIsNone(parse_fields("status height=1", "status", ("height", "tip")))
        self.assertEqual(parse_fields("status height=1 tip=abcd", "status", ("height", "tip"))["height"], "1")


class Pipe(unittest.TestCase):
    def test_child_and_command_serialization(self):
        source = "import sys; print('ready fake', flush=True)\nfor line in sys.stdin:\n if line.strip() == 'quit': break\n print('status height=1 tip=abcd pending=0 peers=0', flush=True)"
        child = NodeSession(sys.executable, ["-u", "-c", source])
        try:
            self.assertEqual(child.events.get(timeout=10), "ready fake")
            child.ready = True
            with self.assertRaises(ValueError):
                child.send("status\nquit")
            child.send("status")
            with self.assertRaises(RuntimeError):
                child.send("status")
            self.assertTrue(child.events.get(timeout=10).startswith("status "))
            child.pending = None
            child.stop()
            self.assertIsNone(child.events.get(timeout=10))
            self.assertEqual(child.process.wait(timeout=10), 0)
        finally:
            if child.process.poll() is None:
                child.process.kill()
                child.process.wait()
            child.process.stdin.close()
            child.process.stdout.close()

    @unittest.skipUnless(os.environ.get("LOLCOIN_TEST_NODE"), "requires built node")
    def test_real_wallet_mine_balance(self):
        exe = Path(os.environ["LOLCOIN_TEST_NODE"]).resolve()
        secret = password_bytes("temporary-only-test-password")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            vault = root / "test.vault"
            result = subprocess.run([str(exe), "--password-stdin", "--wallet-create", str(vault)],
                                    input=secret + secret, capture_output=True, timeout=30)
            self.assertEqual(result.returncode, 0, result.stderr.decode("utf-8", "replace"))
            address = result.stdout.decode().strip().split()[1]
            node = NodeSession(exe, ["--password-stdin", "--devnet-v2", str(root / "chain"),
                                     "39030", str(int(time.time()) - 9000), "auto", "--wallet", str(vault), "0"], secret)
            def until(prefix):
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    line = node.events.get(timeout=max(0.1, deadline - time.monotonic()))
                    self.assertIsNotNone(line, "node exited")
                    if line.startswith(prefix):
                        return line
                self.fail("missing " + prefix)
            try:
                self.assertEqual(until("address "), "address " + address)
                limit = int(until("capacity ").split("=")[1])
                self.assertTrue(1 <= limit <= 16)
                until("ready ")
                node.ready = True
                node.send("cpu 0")
                self.assertIn("limit=", until("rejected "))
                self.assertIn("height=0", until("status "))
                node.pending = None
                node.send(f"cpu {limit}")
                stats = parse_fields(until("work "), "work", ("hashes", "threads", "target", "ns"))
                self.assertGreater(int(stats["hashes"]), 0)
                self.assertGreater(int(stats["ns"]), 0)
                self.assertEqual(len(stats["target"]), 64)
                self.assertGreaterEqual(float(stats["difficulty"]), 1.0)
                self.assertEqual(stats["threads"], str(limit))
                self.assertIn("height=1", until("status "))
                node.pending = None
                node.send("balance")
                self.assertIn("immature=5000000000", until("balance "))
                until("status ")
                node.pending = None
                node.send("history 0")
                self.assertIn("earned=5000000000 immature=5000000000", until("history "))
                self.assertIn("kind=reward net=5000000000 depth=1", until("entry "))
                until("status ")
                node.pending = None
                node.stop()
                self.assertEqual(node.process.wait(timeout=30), 0)
            finally:
                if node.process.poll() is None:
                    node.process.kill()
                    node.process.wait()
                node.process.stdin.close()
                node.process.stdout.close()

if __name__ == "__main__":
    unittest.main()
