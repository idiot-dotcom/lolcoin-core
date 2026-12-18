# Transaction authorization — Devnet proposal

Status: Draft for review; not an active consensus rule.

## Model

The first proposed spending condition is one Ed25519 public key (32 bytes).
Each input signature is 64 bytes. The key and amount come from the trusted UTXO,
not from data supplied by the spending transaction.
Multisig and time locks remain separate future spending-condition types.

## Canonical v1 body

All integers are unsigned and big-endian. Preserve input and output order.

| Field | Bytes |
|---|---:|
| Transaction version | 4 |
| Regular transaction kind (0) | 1 |
| Input count | 4 |
| Each input, previous txid and output index | 32 + 4 |
| Output count | 4 |
| Each output, amount, condition type and key | 8 + 1 + 32 |

Ed25519 uses condition type 1. The body excludes signatures. The prototype
limits the estimated body plus 64 bytes per input to 1,000,000 bytes.
The final block limit still requires approval.

The provisional txid is the following body commitment.

`SHA256("LOLCOIN/TX-BODY/V1" || network_id || canonical_body)`

The network identifier is the 32-byte trusted genesis hash. Networks sharing
a genesis hash have no replay protection from this identifier.

## Input signing message v1

Sign these 127 bytes directly with Ed25519 and use strict verification.
Do not pre-hash the signing message.

| Field | Bytes |
|---|---:|
| ASCII `LOLCOIN/TX-SIGN/V1` | 18 |
| Network identifier | 32 |
| Canonical body commitment | 32 |
| Input index | 4 |
| Spent UTXO amount | 8 |
| Spent UTXO condition type (1) and key | 1 + 32 |

The commitment binds the ordered inputs and outputs to the network.
The index identifies the input within that transaction.

## Verification and atomicity

Check version, structure, size, input uniqueness, UTXO presence and maturity,
keys and amounts. Build each message from the common commitment, input index
and trusted UTXO. Verify all signatures before changing state.
A failed transfer leaves the UTXO set intact.

## Acceptance tests

- Valid signature and independent reference vector for the binary encoding.
- Changes to amount, recipient, input, element order, or version.
- Different genesis, signed-input index, UTXO amount, or UTXO key.
- Wrong key, corrupted signature, or missing signature.
- Invalid indices, unknown condition types, or limit violations.
- Double spend is rejected by UTXO state, not by the signature itself.

## Open questions

Before implementing the network format, agree on exact transaction and block
limits, item-count limits, txid and signature commitment, coinbase encoding,
and extension of spending-condition types. This draft must not be used for
real funds until then.

## Field order for the prototype

Each row lists fields in byte order. Widths are in bytes.

```text
body = version[4] kind[1] inputs[4] (txid[32] index[4])* outputs[4] (amount[8] type[1] key[32])*
commitment = SHA256("LOLCOIN/TX-BODY/V1" || network_id || canonical_body)
message = "LOLCOIN/TX-SIGN/V1" network[32] commitment[32] input_index[4] amount[8] type[1] key[32]
```
