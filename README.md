# Vulkan v5.0 Bedrock, Earth, and Magma

Vulkan (VUL) is a privacy-focused blockchain design with a UTXO settlement
layer, Double SHA-512 proof of work, ASERT difficulty, and two Layer 2 systems.
The Rust workspace is the node/runtime. Python is retained under `reference/`
for legacy consensus regression and vector generation; it is not used by the
Rust node.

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
division. Regtest remains on the legacy reference profile so existing
differential fixtures remain usable. The Python reference does not yet
implement the mainnet v5.0 profile, so it cannot validate mainnet consensus
parity. The optional PyO3 compatibility bridge is disabled in normal Rust
builds.
Fee-burn rules are still inactive, and this prototype has not had an external
security audit.

See [docs/consensus.md](docs/consensus.md) for consensus profiles,
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for implementation status, and
[docs/architecture-diagram.md](docs/architecture-diagram.md) for the full
component/data-flow diagram and oracle retirement gates.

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
- `GET /api/v1/earth/status` — Earth pending-transaction pool status
- `GET /healthz` — process health

`POST /api/v1/blocks` is a separate unauthenticated block-ingestion API; it
does not add controls to the dashboard. `POST /api/v1/earth/transactions`
validates a serialized transaction against the active Bedrock UTXO view and
the bounded Earth pool. Both POST endpoints are unauthenticated. Accepted
blocks are appended and synced to `./vulkan-data/blocks.dat` by default, then
revalidated to rebuild the chain on restart. Set `VULKAN_DATA_DIR` to change
the data directory and `VULKAN_BIND` to change the listen address. Do not
expose the POST endpoints to the public internet. The journal is a prototype
and does not include pruning, compact state storage, or peer synchronization.

### Test locally

Run a separate regtest instance with disposable data:

```sh
VULKAN_NETWORK=regtest \
VULKAN_BIND=127.0.0.1:8080 \
VULKAN_DATA_DIR=/tmp/vulkan-regtest-data \
cargo run -p vulkan-node
```

In another terminal, confirm the node and Earth endpoint respond:

```sh
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/api/v1/status
curl -fsS http://127.0.0.1:8080/api/v1/earth/status
```

Submit the checked-in regtest block to exercise L1 validation and persistence:

```sh
python3 - <<'PY'
import json
import urllib.request

with open("vectors/regtest_block.json", encoding="utf-8") as vector_file:
    block_hex = json.load(vector_file)["block_hex"]
request = urllib.request.Request(
    "http://127.0.0.1:8080/api/v1/blocks",
    data=json.dumps({"block_hex": block_hex}).encode(),
    headers={"Content-Type": "application/json"},
    method="POST",
)
with urllib.request.urlopen(request) as response:
    print(response.read().decode())
PY
```

The node currently has no peer synchronization, so this tests its local APIs,
not a multi-node network. Stop it with Ctrl-C.

### Install on a Linux server with systemd

Build on the server (or on a compatible Linux host), then install the service
unit. The Rust node build does not require Python:

```sh
sudo apt update
sudo apt install -y build-essential pkg-config git curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source "$HOME/.cargo/env"
git clone https://github.com/TrixNoOne/VulkanBlocks.git /opt/vulkan
cd /opt/vulkan
cargo build --release -p vulkan-node
sudo useradd --system --home /opt/vulkan --shell /usr/sbin/nologin vulkan
sudo install -m 0644 deploy/vulkan-node.service /etc/systemd/system/vulkan-node.service
sudo systemctl daemon-reload
sudo systemctl enable --now vulkan-node
sudo systemctl status vulkan-node
journalctl -u vulkan-node -f
```

The service binds to `127.0.0.1:8080` and stores blocks in
`/var/lib/vulkan-node`. To inspect it from your workstation without exposing
the unauthenticated POST APIs, create an SSH tunnel:

```sh
ssh -L 8080:127.0.0.1:8080 your-user@your-server
```

Then open <http://127.0.0.1:8080/> locally. For a public dashboard, put a
reverse proxy in front of the service and allow only `GET /`, `GET /healthz`,
`GET /api/v1/status`, and `GET /api/v1/earth/status`; deny
`/api/v1/blocks` and `/api/v1/earth/transactions`. See
[deploy/vulkan-node.service](deploy/vulkan-node.service).

The current L2 crates define Earth and Magma protocol messages over the
bounded shared frame codec in `vulkan-p2p`; the node does not open L2 peer
ports yet. The server test above exercises the local Earth HTTP pool, not
Earth/Magma peer-to-peer connectivity.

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

Python 3.12 is used only when running the retained Python suite or building
the optional PyO3 module:

```sh
python3.12 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt -r requirements-dev.txt maturin
```

Run the Rust workspace checks without Python:

```sh
source "$HOME/.cargo/env"
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

To explicitly build the optional Python extension, install Python development
headers and enable the bridge feature:

```sh
PYO3_PYTHON=/usr/bin/python3.12 cargo build -p vulkan-core --features python
```

The oracle tests remain useful for regression checks:

```sh
cd reference
../.venv/bin/python -m pytest
```
