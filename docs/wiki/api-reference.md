# Vulkan Rust Dashboard and Status API

This document describes the endpoints currently served by `vulkan-node`.
They are read-only and report the verified embedded mainnet genesis header
plus the node's implementation status. The prototype does not sync, accept
blocks, serve transactions, or expose a mempool.

The server binds to `0.0.0.0:8080` by default. It has no authentication and
returns public status only. Do not extend its response with secrets or
private operational data.

## Endpoints

### `GET /`

Serves the browser dashboard. It refreshes the status endpoint every five
seconds and includes a human-readable summary plus the complete JSON response.
There are no controls for editing node state or tuning configuration.

### `GET /api/v1/status`

Returns current process metadata and detailed genesis/consensus status:

```json
{
  "node": {
    "name": "Vulkan Rust Node",
    "version": "0.1.0",
    "network": "mainnet",
    "started_at_unix": 0
  },
  "chain": {
    "state": "genesis-only",
    "height": 0,
    "known_blocks": 1,
    "tip_hash": "<verified genesis hash>",
    "synchronization": "not-implemented",
    "peer_count": null,
    "mempool_transactions": null
  },
  "genesis": {
    "verified": true,
    "height": 0,
    "hash": "<verified genesis hash>",
    "version": 1,
    "previous_hash": "<64-byte zero hash>",
    "merkle_root": "<genesis merkle root>",
    "timestamp_unix": 1793318400,
    "nonce": 4551610,
    "target_decimal": "<512-bit target>",
    "target_hex": "<512-bit target>",
    "proof_of_work_decimal": "<512-bit hash value>",
    "proof_of_work_hex": "<genesis hash>",
    "block_work": "4194304"
  },
  "validation": {
    "genesis_header": "verified",
    "subsequent_headers": "not-implemented",
    "block_transactions": "not-implemented",
    "scripts_and_utxo": "not-implemented",
    "persistent_storage": "not-implemented",
    "fork_choice_and_reorgs": "not-implemented",
    "peer_network": "not-implemented",
    "mining": "not-implemented",
    "layer_two": "not-implemented"
  },
  "consensus": {
    "compatibility": "oracle-compatible primitives; differs from v5.0 targets",
    "header_size_bytes": 184,
    "proof_of_work": "double-sha512",
    "target_spacing_seconds": 120,
    "asert_half_life_seconds": 43200,
    "genesis_pow_limit_decimal": "<integer>",
    "coinbase_maturity_blocks": 100,
    "max_block_size_bytes": 1000000,
    "max_money_units": 3200000000000000000,
    "oracle_initial_subsidy_units": 314520000,
    "oracle_halving_interval_blocks": 1051200,
    "oracle_asert_division": "truncated-toward-zero",
    "v5_target_initial_subsidy_units": 1268000000,
    "v5_target_emission_era_blocks": 788400,
    "v5_target_asert_division": "euclidean"
  },
  "uptime_seconds": 0
}
```

Large integer hashes, targets, proof-of-work values, and work values are
serialized as decimal or hexadecimal strings to avoid JSON number precision
loss. `peer_count` and `mempool_transactions` are `null` because those
subsystems are not implemented; they do not represent zero.

**Consensus compatibility is unresolved.** The current Python oracle and Rust
primitives use the `oracle_*` values and truncated-toward-zero ASERT division.
The `v5_target_*` values describe the supplied v5.0 design target only and
are not active consensus settings. See [the consensus status](../consensus.md).

### `GET /healthz`

Returns `200 OK` when the HTTP process is healthy:

```json
{"status":"ok"}
```

All other routes are absent. Mutation methods, including `POST` to the status
endpoint, are not supported and return `405 Method Not Allowed`.
