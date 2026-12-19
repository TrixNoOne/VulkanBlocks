# Vulkan Rust Dashboard and Node API

The public dashboard is read-only and reports detailed live state from the
Rust active-chain validator. It does not expose controls for changing node
configuration. The separate block-ingestion endpoint accepts serialized blocks
for validation; accepted state exists only in memory and is lost on restart.

The server binds to `0.0.0.0:8080` by default and has no authentication. Do not
expose sensitive information through status responses. This implementation is
not production-ready: it has no peer synchronization, persistence,
side-branch storage, or reorganization support.

## Endpoints

### `GET /`

Serves the dashboard, which refreshes status every five seconds. It contains
no state-editing or node-tuning controls.

### `GET /api/v1/status`

Returns node metadata, the current active-chain tip, consensus settings,
validation capabilities, cumulative work, emitted units, and UTXO-set
statistics. Large integer values are serialized as decimal or hexadecimal
strings to avoid JSON number precision loss. Peer and mempool counts are
`null` because those subsystems are not implemented.

The `validation` object identifies implemented behavior and limitations,
including the supported P2PKH, OP_TRUE, and oracle-compatible HTLC/CLTV
scripts. Other scripts fail closed. The `consensus` object reports the active
profile, initial subsidy, emission schedule, and ASERT division mode.
Mainnet uses v5.0 rules; regtest reports the legacy oracle-compatible profile.
The v5 emission recurrence is `S_(k+1) = floor(S_k * 31 / 32)` with 788,400
reward blocks per era; its integer-rounded total is 319,901,114.0295 VUL.
This is the exhausted total, not the cumulative supply after era 73.

### `POST /api/v1/blocks`

Submits one serialized block encoded as hexadecimal:

```json
{
  "block_hex": "010000..."
}
```

The body is limited to the configured maximum block size. A parse/encoding
error returns an appropriate 4xx response. A parsed block returns its
acceptance result and the resulting active tip:

```json
{
  "status": "ACCEPTED",
  "reason": "",
  "block_hash": "<128-character block hash>",
  "active_tip_hash": "<128-character block hash>",
  "active_height": 1
}
```

Possible result statuses are `ACCEPTED`, `ORPHAN`, `DUPLICATE`, `INVALID`, and
`STORAGE_ERROR`. Valid blocks extending any known branch are retained;
`ACCEPTED` does not necessarily mean the active tip changed. The active branch
is selected by cumulative work, and the returned tip fields always describe
the current active tip after processing. Unknown-parent blocks are not
retained. This is a block-ingestion API, not a dashboard editing control. The
API is unauthenticated, so consider network-level access controls before
exposing it to untrusted clients.

### `GET /healthz`

Returns `200 OK` when the HTTP process is healthy:

```json
{"status":"ok"}
```

Mutation methods on the dashboard or status endpoints are not supported and
return `405 Method Not Allowed`.
