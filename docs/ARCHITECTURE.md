# Vulkan v5.0 Architecture

## 1. Overview and Design Goals

Vulkan (VUL) is designed as a three-layer ecosystem:
- **L1 Bedrock**: UTXO settlement, Double SHA-512 PoW, per-block ASERT
- **L2 Earth**: zero-confirmation relay with secp256k1 validation
- **L2 Magma**: 2-of-2 HTLC state channels with CLTV
- **Tokenomics target**: 12.68 VUL initial subsidy, 788,400-block eras with
  31/32 retention per era, and a 32-billion-VUL hard cap
- **Fee burn target**: usage-driven EMA, K=8192, with a 5%-25% base range and
  a 30%-90% ceiling

These are the v5.0 design targets supplied for the project. The current Python
oracle and shared vectors still encode older emission and ASERT rounding
rules; see the compatibility warning in the root README and
`docs/consensus.md`.

## 2. Repository Structure

```
reference/          Python consensus oracle and regression tests
  core/             Consensus modules (params, tx, block, script, difficulty, genesis, address, chain, storage)
  tests/            Test suite (426 tests)
  tools/            export_vectors.py, export_scenarios.py
vectors/            Shared golden test vectors generated from the oracle
docs/               Protocol and architecture documentation
crates/vulkan-core/   Shared consensus primitives and PyO3 extension
crates/vulkan-earth/  Validated zero-confirmation transaction-pool foundation
crates/vulkan-magma/  Signed payment-channel state foundation
crates/vulkan-node/   Rust headless-capable node and read-only dashboard
crates/vulkan-p2p/    Bounded shared JSON frame codec for peer protocols
crates/vulkan-wallet/ Rust encrypted local wallet and P2PKH signer
```

## 3. Data Formats

### Block Header (184 bytes)
```
version:u32 (LE) | height:u32 (LE) | prev_hash:64 | merkle_root:32 |
timestamp:u64 (LE) | target:64 (BE) | nonce:u64 (LE)
```

### Transaction
```
version:u32 | n_in:varint | input* | n_out:varint | output* | lock_time:u32
```
Input: `prev_txid:32 | prev_index:u32 | len(script_sig):varint | script_sig | sequence:u32`
Output: `value:u64 | len(script_pubkey):varint | script_pubkey`

### Address (Base58Check)
```
version:1 | hash160(compressed_pubkey):20 | checksum:4
```
Version: 0x56 (mainnet), 0x74 (testnet). Checksum = first 4 bytes of sha256(sha256(version + payload)).

### Coinbase Height Encoding (BIP34-style)
Minimal little-endian CScriptNum, padded to at least 2 bytes.

## 4. Hashing and PoW

- **PoW**: `sha512(sha512(header))` compared as 512-bit big-endian integer <= target
- **txid**: `sha256(sha256(serialized_tx))`
- **merkle**: Bitcoin-style (duplicate last if odd)
- **UTXO set hash**: Deterministic SHA-256 of sorted UTXOs

## 5. Consensus Rules

See `docs/consensus.md` for full specification.

### Key Rules
- No floats; amounts in units of 10^-8 VUL
- No `time.time()` in consensus; `now` is always a parameter
- No admin keys, no premine
- Fork choice by cumulative work, not chain length
- Atomic reorgs with undo data
- Checkpoints prevent forks below the last checkpoint

## 6. Difficulty (ASERT)

- Per-block retarget using integer-only arithmetic
- `exponent = ((t_parent - t_a) - TARGET_SPACING * (h - h_a - 1)) * 65536 // HALF_LIFE`
- v5.0 target: Euclidean division; current oracle: truncated toward zero
- Cubic polynomial approximation for fractional part
- Result clamped to [MIN_TARGET, pow_limit]

## 7. Emission

- v5.0 target: 12.68 VUL (1,268,000,000 units)
- 31/32 retention per 788,400-block reward era with integer floor rounding
- Subsidy reaches zero at era 570; total issuance is 319,901,114.0295 VUL
- Total cap: 32 billion VUL
- Cumulative emission tracked per block

## 8. Scripts

Supported opcodes: OP_0, OP_PUSHDATA1/2/4, OP_1..OP_16, OP_IF, OP_ELSE, OP_ENDIF,
OP_DROP, OP_DUP, OP_EQUALVERIFY, OP_SHA256, OP_HASH160, OP_CHECKSIG,
OP_CHECKLOCKTIMEVERIFY.

- P2PKH: `OP_DUP OP_HASH160 <hash> OP_EQUALVERIFY OP_CHECKSIG`
- HTLC: claim with preimage (SHA-256) or refund after timelock (CLTV)
- Strict DER signatures with low-S
- SIGHASH_ALL with network tag

## 9. Chain Management

- UTXO set in SQLite (storage.py)
- Undo data for atomic reorgs
- Fork choice by cumulative work
- Checkpoint protection against deep forks

## 10. Current Rust Migration Status

The Rust workspace implements transaction and address primitives, block
serialization and structural checks, ASERT arithmetic, consensus parameters,
and active-chain block/UTXO validation. Mainnet uses the v5.0 emission and
Euclidean ASERT profile; regtest preserves the Python-oracle profile for
existing fixtures. `vulkan-node` serves a read-only status dashboard and a
separate block-ingestion API. Accepted blocks are stored in an append-only
journal and replayed at startup; peer networking and mining are not yet
ported. Earth and Magma have separate Rust crates with initial validation,
state, and typed message models; `vulkan-p2p` provides bounded frame encoding.
No live peer listeners or channel settlement are implemented yet. Unsupported
script types fail closed.
`reference/` remains the executable oracle until consensus discrepancies with
the v5.0 target are resolved. The wallet supports local key generation,
encrypted storage, address derivation, and P2PKH input signing; UTXO discovery,
coin selection, broadcast, and mnemonic recovery remain future work.

## 11. Testing Strategy

- Unit tests: each module tested independently
- Differential tests: Python oracle vs Rust implementation
- Fuzz tests: hypothesis-based byte mutation
- Mutation tests: tools/mutation_check.py
- Golden vectors: tools/export_vectors.py
- Localnet: multi-node integration tests

## 12. Known Limitations

- Python reference is the oracle; Rust implementation is in progress
- No external security audit yet
- Small network susceptible to 51% attacks
- Manual checkpoint management
- Experimental project: no guaranteed value, no refunds, not investment advice
