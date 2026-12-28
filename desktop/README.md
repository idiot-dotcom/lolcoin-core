# LOLCOIN desktop QA · Windows and Linux

**Closed Devnet v2 only.** Experimental, unsigned, no real funds. One application shell has Wallet and Miner views, one node process and one private database. Launch either view independently; do not run two processes on the same database. No network RPC; all commands use the existing local node stdin/stdout protocol.

## Setup / Запуск

1. Download both archives from the **same successful Local node run**. Extract into a local folder, check SHA-256 against CI packaging logs. Python 3.10+ with Tcl/Tk is required for this initial source-based desktop bundle; no Rust, pip or third-party Python packages. Windows: install Python from python.org with the launcher and Tcl/Tk. Linux: install your distribution's python3-tk. On Linux make the binary executable: `chmod +x lolcoin-node`.
2. Windows: double-click `LOLCOIN-Wallet.cmd` or `LOLCOIN-Miner.cmd`. Linux: `python3 devnet_gui.py --wallet` or `python3 devnet_gui.py --miner`. Use the provided binary next to the script. Both views are available in the same application.
3. Use two physical PCs on a trusted isolated private IPv4 /24. Restrict firewall TCP to the other PC and assigned port; no public listeners, port forwarding or firewall disable. Follow [two-PC QA](https://github.com/idiot-dotcom/lolcoin-core/blob/main/docs/DEVNET_TWO_PC_QA.md) for firewall and permissions. Use separate local data directories with owner-only permissions; not a synced folder.
4. On both PCs click Create vault, use distinct test passwords and file names. Back up and restore into a **new filename**; record address. To return to the original wallet, restore the original file name in the Wallet file field; never overwrite an existing file.
5. Set START once on PC A and copy that number to PC B. Assign ports 39022/39023, fill each own private IP. Click Open wallet + node on each. Compare PeerIds directly, enter each other's IP:port and PeerId, click Pair. Wait for peers=1 on both. Never share the vault, password or identity files.
6. On PC A choose Miner and Start mining. Observe accepted requests and stop when the wallet has mature funds (100-block coinbase maturity). Stop waits for the current bounded mine request. Miner can also run without an unlocked wallet via the public payout address; the same view is available within a wallet session.
7. Set recipient, amount 1 LOL, fee 0.00001 LOL on A; confirm. Wait until B sees pending=1, mine on B to confirm; verify balances and matching height/tip; return 0.2 LOL to A. Restart using the same START, directory and port; recheck convergence. Revoke the pairing after the test. Record sanitized results in #42.

## Limits / Ограничения

- Wallet: one derived address (index 0), display separate balances, encrypted vault create/backup/restore, lock, send, submitted TXID. Full history, confirmation tracking, automatic fees and multiple indices are not yet implemented. Use CLI block explorer for verification. Submitted does not mean confirmed.
- Miner: single node CPU mining via bounded `mine 1` requests, accepted/rejected request totals, elapsed time, stopping between commands. No real hashrate, target or thread count exposed by this CLI; these are intentionally not fabricated. No pool mining. A rejected request stops the loop. Rewards are available/immature balances, not guaranteed final after reorg.
- This is not a standalone signed installer; the launchers depend on Python/Tk and the matching tested node executable. No independent security audit. Password enters the node only through a private redirected stdin pipe (not command line or logs); Python GUI memory is not guaranteed zeroized. Never reuse mainnet keys.
- Both launchers open the same shared application; choose the view you need, not two separate node processes on the same data directory. The separate-app milestones #61/#62 remain open until their remaining acceptance criteria are satisfied.

## Development checks

`python -m unittest discover -s desktop -v` from the repository root tests decimal amounts, validation and a fake child process. Set LOLCOIN_TEST_NODE to a built node path to run the real wallet/pipeline/mining integration check. CI packages the scripts with the verified node. Manual GUI and physical two-PC results are still required.
