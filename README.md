# Vulkan v5.0 Bedrock, Earth, and Magma

Vulkan (VUL) is a privacy-focused blockchain design with a UTXO settlement
layer, Double SHA-512 proof of work, ASERT difficulty, and two Layer 2 systems.
The Rust workspace is the primary application; Python is retained under
`reference/` as a consensus oracle and development failsafe.

## Architecture

- **L1 Bedrock**: UTXO settlement, Double SHA-512 PoW, and per-block ASERT.
- **L2 Earth**: zero-confirmation transaction relay with secp256k1 signature
  validation.
- **L2 Magma**: 2-of-2 HTLC payment channels using
  `OP_CHECKLOCKTIMEVERIFY`.

The L1 block header is 184 bytes: version, height, 64-byte previous hash,
32-byte Merkle root, timestamp, 64-byte target, and nonce. Transaction IDs use
double SHA-256. Mainnet and testnet P2PKH addresses use Base58Check version
bytes `0x56` and `0x74`; coinbase outputs mature after 100 blocks.

## v5.0 tokenomics and consensus targets

- Initial subsidy: **12.68 VUL** (1,268,000,000 vulkano)
- Emission era: **788,400 reward blocks**; each next era retains
  `floor(previous_subsidy × 31 / 32)`
- Hard cap: **32,000,000,000 VUL** (3.2 × 10^18 vulkano)
- Final supply under that recurrence: **319,901,114.0295 VUL** after subsidy
  reaches zero (era 570); through era 73 the cumulative issuance is about
  **289,374,272.289396 VUL**
- Target spacing: **120 seconds**
- Difficulty: radix-65536 ASERT interpolation using Euclidean division
- Fee burn: usage-driven EMA (K=8192), with a 5%-25% base range and a
  30%-90% ceiling

## Implementation status

The Rust core includes transaction encoding/validation primitives, address
support, 184-byte block headers, Double SHA-512 hashing and proof-of-work
checks, ASERT arithmetic, consensus parameter helpers, and verification of
the embedded mainnet genesis header. `vulkan-node` serves a read-only
dashboard with live state from the Rust active-chain validator. It can accept
blocks through a separate ingestion API; accepted blocks are durably recorded
and replayed on startup.

**This is an early integration, not a production or syncing node.** The node
validates blocks extending any known branch and activates the chain with the
most cumulative proof-of-work, including reorganizations. The append-only block
journal rebuilds all retained branch state at startup. Branch state currently
copies each branch's UTXO set, so memory use is not suitable for a production
chain. Peer networking, mining, and fee-burn accounting are not implemented
in Rust. Unsupported script types fail closed;
the current script engine supports P2PKH, OP_TRUE, and oracle-compatible
HTLC/CLTV, but not complete Layer 2 channels. The Rust workspace now contains
an Earth validated transaction-pool/protocol foundation and a Magma
signature-checked channel-state foundation:

- `vulkan-earth` validates pending transactions against the active Bedrock
  UTXO view, rejects pending double-spends, and bounds the pool by count and
  bytes. It does not yet support unconfirmed dependency chains or run peers.
- `vulkan-magma` verifies both participants' signatures on each monotonic,
  value-conserving channel update. Channel IDs bind the network, funding
  outpoint, participants, and capacity. Funding proofs, on-chain settlement,
  and peer networking are not yet integrated.

Rust mainnet now activates the v5.0 emission recurrence and Euclidean ASERT
division. Regtest remains on the legacy Python-oracle profile so the existing
differential fixtures remain usable. The Python oracle does not yet implement
the mainnet v5.0 profile, so it cannot validate mainnet consensus parity.
Fee-burn rules are still inactive, and this prototype has not had an external
security audit.

See [docs/consensus.md](docs/consensus.md) for the behavior encoded by the
current oracle and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the
implementation structure.

## Run the Rust dashboard

Install the stable Rust toolchain using rustup. The dashboard binds to all
interfaces on port 8080 by default:

```sh
source "$HOME/.cargo/env"
cargo run -p vulkan-node
```

Open <http://127.0.0.1:8080/> locally or use the server's public address.
The dashboard exposes detailed live chain status, genesis fields, proof of
work, consensus parameters, and implementation readiness. The dashboard and
status endpoints are read-only:

- `GET /` — browser dashboard
- `GET /api/v1/status` — live node and chain status as JSON
- `GET /healthz` — process health

`POST /api/v1/blocks` is a separate unauthenticated block-ingestion API; it
does not add controls to the dashboard. Accepted blocks are appended and
synced to `./vulkan-data/blocks.dat` by default, then revalidated to rebuild
the chain on restart. Set `VULKAN_DATA_DIR` to change the data directory and
`VULKAN_BIND` to change the listen address. Consider network access controls
before exposing the ingestion endpoint publicly. The journal is a prototype
and does not include pruning, compact state storage, or peer synchronization.

## Create and use a local wallet

The Rust wallet writes a local encrypted keystore. Its password is entered
interactively, never as a command-line argument:

```sh
cargo run -p vulkan-wallet -- new mainnet ./vulkan-mainnet.wallet
cargo run -p vulkan-wallet -- address ./vulkan-mainnet.wallet
```

The keystore uses Argon2id and XChaCha20-Poly1305, is created with owner-only
permissions on Unix, and refuses to overwrite an existing file. Back up the
encrypted wallet file and keep its password safe; there is not yet a mnemonic
recovery flow, automatic UTXO discovery, coin selection, broadcast, or balance
sync. `sign-input` signs a supplied raw transaction input only when its
previous P2PKH output belongs to the wallet.

## Development setup

Python 3.12 is used for the retained oracle and PyO3 tests:

```sh
python3.12 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt -r requirements-dev.txt maturin
```

Run Rust checks:

```sh
source "$HOME/.cargo/env"
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

The oracle tests remain useful for regression checks:

```sh
cd reference
../.venv/bin/python -m pytest
```
