"""Devnet-only desktop QA tools. No independent consensus or key storage."""
from __future__ import annotations

import ipaddress
import os
from pathlib import Path
import queue
import re
import subprocess
import sys
import threading
import time
try:
    import tkinter as tk
    from tkinter import ttk, messagebox, simpledialog, filedialog
except ImportError:
    tk = None  # Headless backend tests do not need Tcl/Tk.

ATOMS = 100_000_000
MAX_U64 = 2**64 - 1
ADDR = re.compile(r"loldev1[0-9a-z]{10,90}")
PEER = re.compile(r"[1-9A-HJ-NP-Za-km-z]{20,100}")


def atoms(text: str) -> int:
    if not re.fullmatch(r"[0-9]{1,20}(?:\.[0-9]{1,8})?", text):
        raise ValueError("Use decimal LOL with up to 8 fractional digits")
    whole, _, frac = text.partition(".")
    value = int(whole) * ATOMS + int(frac.ljust(8, "0") or "0")
    if value > MAX_U64:
        raise ValueError("Amount exceeds protocol range")
    return value


def lol(value: str | int) -> str:
    whole, frac = divmod(int(value), ATOMS)
    return f"{whole}.{frac:08d}"


def token(pattern, value, label):
    if not pattern.fullmatch(value):
        raise ValueError(f"Invalid {label}")
    return value


def port(text):
    if not re.fullmatch(r"[0-9]{5}", text) or not 39000 <= int(text) <= 39031:
        raise ValueError("Port must be 39000–39031")
    return text


def private_ip(value):
    ip = ipaddress.IPv4Address(value)
    allowed = ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16")
    if not any(ip in ipaddress.IPv4Network(net) for net in allowed) or ip.packed[-1] in (0, 255):
        raise ValueError("Use a private IPv4 host in a trusted /24")
    return str(ip)


def pair_target(value, own):
    if not own:
        return port(value)
    host, sep, p = value.partition(":")
    host = private_ip(host)
    if not sep or host == own or host.rsplit(".", 1)[0] != own.rsplit(".", 1)[0]:
        raise ValueError("Use another private host in the same /24")
    return host + ":" + port(p)


def password_bytes(password):
    raw = password.encode("utf-8")
    if not 12 <= len(raw) <= 1024 or b"\r" in raw or b"\n" in raw:
        raise ValueError("Password must be 12–1024 bytes, without line breaks")
    return raw + b"\n"


def parse_fields(line, prefix, keys):
    if not line.startswith(prefix + " "):
        return None
    fields = dict(part.split("=", 1) for part in line.split()[1:] if "=" in part)
    if not all(k in fields for k in keys):
        return None
    return fields


def binary_path():
    name = "lolcoin-node.exe" if os.name == "nt" else "lolcoin-node"
    location = sys.executable if getattr(sys, 'frozen', False) else __file__
    return Path(location).resolve().parent / name


def default_root():
    base = Path(os.environ["LOCALAPPDATA"]) if os.name == "nt" else Path.home() / ".local" / "share"
    return base / "LOLCOIN-Devnet-QA"


def private_dir(path):
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    if os.name != "nt" and path.stat().st_mode & 0o077:
        raise ValueError("Private data folder must have owner-only permissions (chmod 700)")


class NodeSession:
    """One local process, one in-flight command; no shell, no external RPC."""
    def __init__(self, executable, args, secret=None):
        self.events = queue.Queue()
        self.pending = None
        self.failed = False
        self.ready = False
        self.process = subprocess.Popen(
            [str(executable), *args], stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
        )
        try:
            if secret is not None:
                self.process.stdin.write(secret)
                self.process.stdin.flush()
        except OSError:
            self.process.terminate()
            raise
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for raw in self.process.stdout:
            self.events.put(raw.decode("utf-8", errors="replace").rstrip("\r\n"))
        self.events.put(None)

    def send(self, command):
        if self.pending is not None or not self.ready or self.process.poll() is not None:
            raise RuntimeError("Node is not ready for another command")
        if "\r" in command or "\n" in command:
            raise ValueError("Line breaks not allowed")
        self.process.stdin.write((command + "\n").encode("utf-8"))
        self.process.stdin.flush()
        self.pending = command
        self.failed = False

    def stop(self):
        if self.process.poll() is None:
            self.process.stdin.write(b"quit\n")
            self.process.stdin.flush()


class Desktop:
    def __init__(self, root, initial):
        self.root = root
        self.session = None
        self.stopping = False
        self.closing = False
        self.mining = False
        self.started = None
        self.elapsed = 0
        self.mined = 0
        self.rejected = 0
        self.next_poll = 0
        self.next_mine = 0
        self.history_due = False
        self.offset = self.total = 0
        self.latest = None
        self.was_confirmed = False
        self.workers = 1
        self.hashes = self.search_ns = 0
        self.wallet_open = False
        self.task = False
        self.task_events = queue.Queue()
        self.own_ip = ""
        self.root.title("LOLCOIN Devnet v2 — desktop QA")
        self.root.geometry("910x790")
        self.root.minsize(740, 620)
        self.vars = {}
        self.entries = {}
        main = ttk.Frame(root, padding=8)
        main.pack(fill="both", expand=True)
        ttk.Label(main, text="CLOSED DEVNET v2 • TEST COINS ONLY").pack(anchor="w")
        settings = ttk.LabelFrame(main, text="Local node / one session", padding=6)
        settings.pack(fill="x")
        self.field(settings, "Binary", "exe", str(binary_path()), 0)
        self.field(settings, "Private data directory", "dir", str(default_root()), 1)
        self.field(settings, "Wallet file", "vault", "wallet.vault", 2)
        self.field(settings, "Port", "port", "39022", 3)
        self.field(settings, "Shared START Unix", "start", "", 4)
        self.field(settings, "Private IP (blank = localhost)", "ip", "", 5)
        ttk.Button(settings, text="Set START once", command=self.guarded(self.set_start)).grid(row=4, column=2)
        self.field(settings, "Payout / receive address", "address", "", 6)
        controls = ttk.Frame(settings)
        controls.grid(row=7, column=0, columnspan=3, sticky="ew")
        self.button(controls, "Open wallet + node", self.open_wallet)
        self.button(controls, "Start mining-only node", self.open_public)
        self.button(controls, "Stop node", self.stop)
        self.state = tk.StringVar(value="Stopped")
        ttk.Label(main, textvariable=self.state).pack(anchor="w")
        self.peer_id = tk.StringVar(value="—")
        self.status = tk.StringVar(value="Height — | Peers — | Pending — | Tip —")
        ttk.Label(main, textvariable=self.peer_id, wraplength=850).pack(anchor="w")
        ttk.Label(main, textvariable=self.status, wraplength=850).pack(anchor="w")
        pair = ttk.LabelFrame(main, text="Explicit peer pairing (compare PeerIds in person)", padding=5)
        pair.pack(fill="x")
        self.field(pair, "Peer target", "target", "", 0)
        self.field(pair, "PeerId", "peer", "", 1)
        ttk.Button(pair, text="Pair", command=self.guarded(self.pair)).grid(row=0, column=2)
        ttk.Button(pair, text="Revoke", command=self.guarded(self.revoke)).grid(row=1, column=2)
        ttk.Button(pair, text="Copy own PeerId", command=self.guarded(lambda: self.copy(self.peer_id.get().removeprefix("PeerId: ")))).grid(row=2, column=1, sticky="w")
        tabs = ttk.Notebook(main)
        self.tabs = tabs
        tabs.pack(fill="both", expand=True)
        wallet = ttk.Frame(tabs, padding=8)
        miner = ttk.Frame(tabs, padding=8)
        tabs.add(wallet, text="Wallet")
        tabs.add(miner, text="Miner")
        tabs.select(miner if initial == "miner" else wallet)
        self.balances = tk.StringVar(value="Available — | Immature — | Reserved — | Pending —")
        ttk.Label(wallet, textvariable=self.balances, wraplength=820).pack(anchor="w")
        row = ttk.Frame(wallet)
        row.pack(fill="x")
        for title, func in [
            ("Create vault", self.create), ("Backup", lambda: self.backup(False)),
            ("Restore", lambda: self.backup(True)), ("Lock", self.lock),
            ("Copy address", lambda: self.copy(self.get("address"))),
        ]:
            self.button(row, title, func)
        form = ttk.Frame(wallet)
        form.pack(fill="x")
        self.field(form, "Recipient", "recipient", "", 0)
        self.field(form, "Amount LOL", "amount", "1", 1)
        self.field(form, "Fee LOL", "fee", "0.00001", 2)
        ttk.Button(form, text="Send", command=self.guarded(self.send_payment)).grid(row=3, column=1, sticky="w")
        self.last_payment = tk.StringVar(value="No transaction submitted in this session.")
        ttk.Label(wallet, textvariable=self.last_payment, wraplength=820).pack(anchor="w")
        history = ttk.Frame(tabs, padding=6)
        tabs.add(history, text="History")
        nav = ttk.Frame(history)
        nav.pack(fill="x")
        self.button(nav, "Newer", lambda: self.page(-50))
        self.button(nav, "Older", lambda: self.page(50))
        self.page_label = tk.StringVar(value="Open a node to view transactions")
        ttk.Label(nav, textvariable=self.page_label).pack(side="left")
        cols = ("Type", "Net LOL", "Confirmations", "Transaction ID")
        self.rows = ttk.Treeview(history, columns=cols, show="headings", height=7)
        for col, width in zip(cols, (84, 145, 106, 410)):
            self.rows.heading(col, text=col)
            self.rows.column(col, width=width)
        scrollbar = ttk.Scrollbar(history, command=self.rows.yview)
        scrollbar.pack(side="right", fill="y")
        self.rows.configure(yscrollcommand=scrollbar.set)
        self.rows.pack(fill="both", expand=True)
        self.rows.bind("<Double-1>", lambda _: self.copy_tx())
        self.metrics = tk.StringVar(value="Stopped | Accepted 0 | Rejected 0 | Elapsed 0 s")
        ttk.Label(miner, textvariable=self.metrics).pack(anchor="w")
        self.speed = tk.StringVar(value="Hashrate —")
        self.target = tk.StringVar(value="PoW target —")
        self.rewards = tk.StringVar(value="Rewards —")
        for var in (self.speed, self.target, self.rewards):
            ttk.Label(miner, textvariable=var, wraplength=810).pack(anchor="w")
        row = ttk.Frame(miner)
        row.pack(fill="x")
        ttk.Label(row, text="CPU threads").pack(side="left")
        self.threads = ttk.Spinbox(row, from_=1, to=1, width=4, state="readonly")
        self.threads.set("1")
        self.threads.pack(side="left")
        self.button(row, "Start mining", self.begin)
        self.button(row, "Stop mining", self.end)
        ttk.Label(miner, text="Stop finishes the current search (up to 100,000 hashes). Rate excludes idle time.").pack(anchor="w")
        ttk.Label(main, text="Event log (no passwords)").pack(anchor="w")
        self.log = tk.Text(main, height=4, state="disabled", wrap="word")
        self.log.pack(fill="both", expand=True)
        root.protocol("WM_DELETE_WINDOW", self.close)
        root.after(100, self.tick)

    def field(self, parent, title, key, value, row):
        parent.columnconfigure(1, weight=1)
        var = tk.StringVar(value=value)
        self.vars[key] = var
        ttk.Label(parent, text=title).grid(row=row, column=0, sticky="w", padx=3, pady=2)
        entry = ttk.Entry(parent, textvariable=var)
        entry.grid(row=row, column=1, sticky="ew", padx=3, pady=2)
        self.entries[key] = entry

    def set_start(self):
        self.idle()
        self.vars["start"].set(str(int(time.time()) - 9000))

    def get(self, key):
        return self.vars[key].get().strip()

    def guarded(self, fn):
        def run():
            try:
                fn()
            except (OSError, ValueError, RuntimeError) as exc:
                messagebox.showerror("LOLCOIN", str(exc), parent=self.root)
        return run

    def button(self, parent, title, func):
        ttk.Button(parent, text=title, command=self.guarded(func)).pack(side="left", padx=3, pady=3)

    def append(self, line):
        self.log.configure(state="normal")
        self.log.insert("end", line + "\n")
        if int(self.log.index("end-1c").split(".")[0]) > 500:
            self.log.delete("1.0", "100.0")
        self.log.see("end")
        self.log.configure(state="disabled")

    def copy(self, text):
        if not text or text == "—":
            raise ValueError("No value to copy")
        self.root.clipboard_clear()
        self.root.clipboard_append(text)

    def paths(self):
        exe = Path(self.get("exe")).expanduser().resolve()
        if not exe.is_file():
            raise ValueError("Select the tested lolcoin-node executable in Binary")
        base = Path(self.get("dir")).expanduser().resolve()
        private_dir(base)
        name = self.get("vault")
        if not re.fullmatch(r"[A-Za-z0-9_-]+\.vault", name):
            raise ValueError("Use a simple wallet file name ending in .vault")
        return exe, base, base / name

    def idle(self):
        if self.session is not None or self.task:
            raise RuntimeError("Stop the node and wait for the current operation first")

    def pass_prompt(self, title):
        value = simpledialog.askstring("Devnet wallet", title, show="*", parent=self.root)
        return None if value is None else password_bytes(value)

    def operation(self, exe, args, secret):
        self.task = True
        self.state.set("Wallet operation in progress")
        def work():
            try:
                result = subprocess.run(
                    [str(exe), "--password-stdin", *args], input=secret,
                    stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=60,
                    creationflags=subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0,
                )
                self.task_events.put((result.returncode, result.stdout.decode("utf-8", "replace")))
            except (OSError, subprocess.TimeoutExpired):
                self.task_events.put((1, "Wallet operation failed or timed out"))
        threading.Thread(target=work, daemon=True).start()

    def create(self):
        self.idle()
        exe, _, vault = self.paths()
        if vault.exists():
            raise ValueError("Vault already exists; choose a new name")
        secret = self.pass_prompt("New unique Devnet password")
        if secret is None:
            return
        again = self.pass_prompt("Repeat password")
        if again is None:
            return
        if secret != again:
            raise ValueError("Passwords do not match")
        self.operation(exe, ["--wallet-create", str(vault)], secret + again)

    def backup(self, restore):
        self.idle()
        exe, _, vault = self.paths()
        if restore:
            src = filedialog.askopenfilename(title="Encrypted backup", parent=self.root)
            dst = str(vault)
        else:
            src = str(vault)
            dst = filedialog.asksaveasfilename(title="Save encrypted backup to a new file", defaultextension=".vault", parent=self.root)
        if not src or not dst:
            return
        if Path(dst).exists():
            raise ValueError("Destination must be a new file")
        secret = self.pass_prompt("Password for source vault")
        if secret is not None:
            self.operation(exe, ["--wallet-restore" if restore else "--wallet-backup", src, dst], secret)

    def launch(self, wallet):
        self.idle()
        exe, base, vault = self.paths()
        start = self.get("start")
        if not re.fullmatch(r"[0-9]{1,19}", start) or not 0 < int(start) <= int(time.time()):
            raise ValueError("Set the same valid START on both PCs; keep it across restarts")
        p = port(self.get("port"))
        ip = private_ip(self.get("ip")) if self.get("ip") else ""
        if ip and not messagebox.askyesno("Private LAN", "Confirm isolated trusted /24 and firewall restricted to the other PC. No internet port forwarding.", parent=self.root):
            return
        payout = "auto" if wallet else token(ADDR, self.get("address"), "Devnet address")
        args = ["--devnet-v2", str(base / "chain"), p, start, payout]
        secret = None
        if wallet:
            if not vault.is_file():
                raise ValueError("Create or restore the wallet first")
            secret = self.pass_prompt("Wallet password")
            if secret is None:
                return
            args = ["--password-stdin", *args, "--wallet", str(vault), "0"]
        if ip:
            args += ["--lan", ip]
        self.session = NodeSession(exe, args, secret)
        for key in ("exe", "dir", "vault", "port", "start", "ip", "address"):
            self.entries[key].configure(state="readonly")
        self.own_ip = ip
        self.wallet_open = wallet
        self.stopping = False
        self.mined = self.rejected = 0
        self.started = None
        self.elapsed = 0
        self.next_poll = 0
        self.history_due = False
        self.offset = self.total = 0
        self.latest = None
        self.was_confirmed = False
        self.last_payment.set("No transaction submitted in this session.")
        self.threads.set("1")
        self.speed.set("Hashrate —")
        self.target.set("PoW target —")
        self.state.set("Starting local node…")

    def page(self, delta):
        self.offset = min(max(0, self.offset + delta), max(0, (self.total - 1) // 50 * 50))
        self.history_due = True

    def copy_tx(self):
        if self.rows.selection():
            self.copy(self.rows.selection()[0])

    def clear_history(self):
        self.rows.delete(*self.rows.get_children())
        self.page_label.set("History unavailable")
        self.rewards.set("Rewards —")

    def open_wallet(self):
        self.launch(True)

    def open_public(self):
        self.launch(False)

    def command(self, command):
        if self.session is None or self.stopping:
            raise RuntimeError("Start the node first")
        self.session.send(command)

    def pair(self):
        self.command("pair " + pair_target(self.get("target"), self.own_ip) + " " + token(PEER, self.get("peer"), "PeerId"))

    def revoke(self):
        self.command("revoke " + token(PEER, self.get("peer"), "PeerId"))

    def lock(self):
        self.command("lock")
        self.wallet_open = False

    def send_payment(self):
        if not self.wallet_open:
            raise RuntimeError("Open an unlocked wallet node first")
        address = token(ADDR, self.get("recipient"), "recipient address")
        amount, fee = atoms(self.get("amount")), atoms(self.get("fee"))
        if not amount or amount + fee > MAX_U64:
            raise ValueError("Invalid payment total")
        if messagebox.askyesno("Confirm Devnet payment", f"Send {lol(amount)} LOL\nFee {lol(fee)} LOL\nTo {address}?", parent=self.root):
            self.command(f"send {address} {amount} {fee}")

    def begin(self):
        if self.session is None or not self.session.ready or self.stopping:
            raise RuntimeError("Start the node first")
        if not self.mining:
            self.workers = int(self.threads.get())
            self.hashes = self.search_ns = 0
            self.speed.set("Measuring…")
            self.threads.configure(state="disabled")
            self.mining = True
            self.started = time.monotonic()
            self.elapsed = 0
            self.next_mine = 0

    def end(self):
        if self.mining and self.started is not None:
            self.elapsed = int(time.monotonic() - self.started)
        self.mining = False
        self.threads.configure(state="readonly")

    def stop(self):
        self.end()
        if self.session is not None and not self.stopping:
            self.stopping = True
            self.state.set("Stopping after current request…")
            self.session.stop()

    def close(self):
        if self.task:
            messagebox.showinfo("LOLCOIN", "Wait for the wallet operation to finish.")
            return
        self.closing = True
        try:
            self.stop()
        except OSError:
            pass
        if self.session is None:
            self.root.destroy()

    def process_line(self, line):
        s = self.session
        if line.startswith("capacity "):
            self.threads.configure(to=int(line.split("=")[1]))
            return
        work = parse_fields(line, "work", ("threads", "hashes", "ns", "target", "difficulty"))
        if work:
            self.hashes += int(work["hashes"])
            self.search_ns += int(work["ns"])
            if self.search_ns:
                rate = self.hashes * 1e9 / self.search_ns
                self.speed.set(f"{rate:,.1f} H/s active | {self.hashes:,} hashes | {work['threads']} thread(s)")
            self.target.set(f"Last accepted difficulty {work['difficulty']} × Devnet minimum\nPoW target 0x{work['target']}")
            return
        if line.startswith(("history-error ", "scanning ")):
            self.clear_history()
            self.page_label.set(line)
            if self.latest:
                self.last_payment.set("Refreshing • " + self.latest)
            self.history_due = line.startswith("scanning ")
            return
        page = parse_fields(line, "history", ("offset", "total", "earned", "immature"))
        if page:
            self.clear_history()
            self.total = int(page["total"])
            start = int(page["offset"])
            if start >= self.total and start:
                self.page(0)
            self.page_label.set(f"  {min(start+1, self.total)}–{min(start+50, self.total)} of {self.total}  •  double-click to copy ID")
            self.rewards.set(f"Active-chain rewards {lol(page['earned'])} LOL | Immature {lol(page['immature'])} LOL")
            return
        if line.startswith("tracked ") and self.latest:
            fields = line.split()
            if fields[1] == "confirmed":
                self.was_confirmed = True
                state = f"{fields[2]} confirmations"
            elif fields[1] == "pending":
                state = "Reorg • pending" if self.was_confirmed else "Pending"
            else:
                state = "Detached" if self.was_confirmed else "Not in chain or queue"
            self.last_payment.set(f"{state} • {self.latest}")
            return
        entry = parse_fields(line, "entry", ("net", "depth", "kind", "id"))
        if entry:
            net = int(entry["net"])
            amount = ("−" if net < 0 else "+") + lol(abs(net))
            depth = int(entry["depth"])
            tx = entry["id"]
            self.rows.insert("", "end", iid=tx, values=(entry["kind"], amount, depth or "Pending", tx))
            return
        if line.startswith("ready "):
            s.ready = True
            self.peer_id.set("PeerId: " + line.rsplit("peer=", 1)[-1])
            self.state.set("Running (closed Devnet)")
        elif line.startswith("address "):
            self.vars["address"].set(line.split()[1])
        elif line.startswith("submitted "):
            self.latest = line.split()[1]
            self.was_confirmed = False
            self.offset = 0
            self.history_due = True
            self.last_payment.set(line + " (not yet confirmed)")
        elif line.startswith(("rejected ", "wallet-error ")):
            s.failed = True
            if s.pending and s.pending.startswith("send "):
                self.last_payment.set(line)
        status = parse_fields(line, "status", ("height", "tip", "pending", "peers"))
        if status is not None:
            self.status.set("Height {height} | Peers {peers} | Pending {pending} | Tip {tip}".format(**status))
            if s.pending and s.pending.startswith("cpu "):
                if s.failed:
                    self.rejected += 1
                    self.end()
                else:
                    self.mined += 1
                self.next_mine = time.monotonic() + 0.25
            s.pending = None
        balance = parse_fields(line, "balance", ("available", "immature", "reserved", "pending"))
        if balance is not None:
            self.balances.set("Available {} | Immature {} | Reserved {} | Pending {}".format(*(lol(balance[k]) for k in ("available", "immature", "reserved", "pending"))))
        if status is None and balance is None:
            self.append(line)

    def tick(self):
        try:
            while True:
                rc, output = self.task_events.get_nowait()
                self.task = False
                self.state.set("Stopped" if rc == 0 else "Wallet operation failed")
                for line in output.splitlines():
                    self.append(line)
                    if rc == 0 and line.startswith("address "):
                        self.vars["address"].set(line.split()[1])
        except queue.Empty:
            pass
        s = self.session
        if s is not None:
            for _ in range(200):
                try:
                    line = s.events.get_nowait()
                except queue.Empty:
                    break
                if line is None:
                    self.end()
                    self.session = None
                    self.clear_history()
                    self.last_payment.set("Node stopped")
                    for key in ("exe", "dir", "vault", "port", "start", "ip", "address"):
                        self.entries[key].configure(state="normal")
                    self.wallet_open = self.mining = self.stopping = False
                    self.state.set("Node exited; see log")
                    self.peer_id.set("—")
                    self.status.set("Height — | Peers — | Pending — | Tip —")
                    self.balances.set("Available — | Immature — | Reserved — | Pending —")
                    break
                self.process_line(line)
            now = time.monotonic()
            if self.session is s and s.ready and not self.stopping and s.pending is None:
                try:
                    if now >= self.next_poll:
                        s.send("balance")
                        self.next_poll = now + 2
                        self.history_due = True
                    elif self.history_due:
                        self.history_due = False
                        s.send(f"history {self.offset}")
                    elif self.mining and now >= self.next_mine:
                        s.send(f"cpu {self.workers}")
                except (OSError, RuntimeError) as exc:
                    self.end()
                    self.append(str(exc))
        elapsed = int(time.monotonic() - self.started) if self.mining and self.started is not None else self.elapsed
        self.metrics.set(f"{'Mining' if self.mining else 'Stopped'} | Accepted in session {self.mined} | Rejected {self.rejected} | elapsed since start {elapsed} s")
        if self.closing and self.session is None:
            self.root.destroy()
        else:
            self.root.after(100, self.tick)


def main():
    if tk is None:
        raise SystemExit("Python 3 with Tk is required (Windows standard Python installer / Linux python3-tk).")
    import json
    executable_mode = Path(sys.executable).stem.lower().endswith("-miner")
    initial = "miner" if "--miner" in sys.argv or executable_mode else "wallet"
    root = tk.Tk()
    app = Desktop(root, initial)
    if "--smoke-test" in sys.argv:
        position = sys.argv.index("--smoke-test")
        if position + 1 >= len(sys.argv):
            root.destroy()
            raise SystemExit(2)
        try:
            root.update_idletasks()
            root.update()
            report = {
                "view": app.tabs.tab(app.tabs.select(), "text"),
                "node": str(binary_path()),
                "node_exists": binary_path().is_file(),
                "frozen": bool(getattr(sys, "frozen", False)),
                "tk": str(tk.TkVersion),
            }
            Path(sys.argv[position + 1]).write_text(json.dumps(report), encoding="utf-8")
        finally:
            root.destroy()
        return
    root.mainloop()


if __name__ == "__main__":
    main()
