# Vulkan v5.0 Magma Core Ecosystem

Vulkan (VUL) is a privacy-focused blockchain design with a UTXO settlement
layer, Double SHA-512 proof of work, ASERT difficulty, and two Layer 2 systems.
The Rust workspace is the primary application; Python is retained under
`reference/` as a consensus oracle and development failsafe.

## Architecture

- **L1 Magma Core**: UTXO settlement, Double SHA-512 PoW, and per-block ASERT.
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
- Emission era: **788,400 blocks**, with 3/4 subsidy decay per era
- Hard cap: **32,000,000,000 VUL** (3.2 × 10^18 vulkano)
- Stated final supply: approximately **319.9M VUL** after era 73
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
blocks through a separate ingestion API; accepted blocks are held in memory.

**This is an early integration, not a production or syncing node.** Block
acceptance is linear-only and in-memory. Peer networking, persistence,
side-branch fork choice/reorganizations, mining, fee-burn accounting, and both
Layer 2 systems are not implemented in Rust. Unsupported script types fail
closed.

**Consensus compatibility is unresolved:** the existing Python oracle and
shared fixtures currently define a 3.1452 VUL subsidy with 1,051,200-block
halvings and ASERT division truncated toward zero. These differ from the v5.0
targets above. Rust's primitive ports currently match the Python oracle;
do not use them to launch a v5.0 public network until the specification and
oracle are reconciled and new differential vectors are approved.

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
does not add controls to the dashboard. State is not persisted across
restarts. Set `VULKAN_BIND` to change the listen address. Consider network
access controls before exposing the ingestion endpoint publicly.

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

`wallet/` remains a standalone legacy prototype outside the workspace.
