# Transaction authorization — Devnet proposal

Status: Draft for review; not an active consensus rule.

## Model

The first proposed spending condition is one Ed25519 public key (32 bytes).
Each input signature is 64 bytes. The key comes from the trusted UTXO,
not from data supplied by the spending transaction.
Multisig and time locks remain separate future spending-condition types.

## Proposed v1 signing message

The proposal signs the following bytes directly with ordinary Ed25519
and strict verification, without a separate pre-hash.
All integers are unsigned, big-endian. Element order is preserved.

| Field | Size |
|---|---:|
| ASCII `LOLCOIN/TX-SIGN/V1` | 18 |
| Network identifier (trusted genesis hash) | 32 |
| Transaction version | 4 |
| Input count | 4 |
| Each input: txid, output index | 32 + 4 |
| Output count | 4 |
| Each output: amount, condition type (1), key | 8 + 1 + 32 |
| Index of the input being signed | 4 |
| Spent UTXO amount | 8 |
| Spent UTXO condition type (1), key | 1 + 32 |

Signatures are not included in the signed message. Every input and output
is included so the recipient, amount, or input set cannot be changed.
The network identifier comes from trusted chain context.
Different networks must have different genesis blocks; identical genesis
does not prevent replay between such networks.

## Verification

First validate structure, size and index limits, UTXO presence, maturity,
and amounts. Then construct each input's message from the transaction and
the corresponding trusted UTXO. Verify every signature with
`verify_signature`. On any failure, state remains unchanged.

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
