# Vulkan v5.0 Magma Core - Tokenomics

## Status

The v5.0 emission recurrence below is now represented by Rust and Python
target helpers and shared vectors. It is **not yet the active L1 consensus
rule**: the live Rust chain still follows the Python oracle schedule until the
complete v5 consensus rules are activated together.

## Emission schedule

| Parameter | Value |
|---|---:|
| Initial subsidy `S_0` | 1,268,000,000 vulkano (12.68 VUL) |
| Reward blocks per era | 788,400 |
| Retention per era | 31/32 |
| Hard cap | 32,000,000,000 VUL (3.2 × 10^18 vulkano) |

Era `k` subsidy, in integer vulkano:

```
S_0 = 1,268,000,000
S_(k+1) = floor(S_k * 31 / 32)
```

Block-height mapping:

```
subsidy(0) = 0
subsidy(h) = S_floor((h - 1) / 788,400), for h >= 1
```

This assigns exactly 788,400 reward blocks to each era: era 0 is heights
1–788,400 and era 1 begins at height 788,401. Rounding happens once when
computing each next era's subsidy; each block in that era receives that
integer amount.

The recurrence becomes zero at `S_570`. Summing the rewards across eras 0
through 569 gives:

```
31,990,111,402,950,000 vulkano = 319,901,114.0295 VUL
```

Through the end of era 73, cumulative issuance is
28,937,427,228,939,600 vulkano (289,374,272.289396 VUL), and `S_73` is still
124,903,451 vulkano per block. Therefore ~319.9M VUL is the total after
subsidy exhaustion, **not** the supply at the end of era 73.

This final supply is approximately 1% of the 32-billion-VUL hard cap. The
hard cap remains a separate upper bound.

## Shared equality vectors

`vectors/v5_emission.json` is consumed by both implementations:

- Rust: `crates/vulkan-core/src/params.rs`
- Python target/oracle helper: `reference/core/params.py`
- Python tests: `reference/tests/test_v5_emission.py`

The existing `block_subsidy` functions remain the active oracle-compatible
schedule. Do not treat the target helper's tests as proof that v5 emission
has been activated in block validation.

## Not implemented

No tokenomics HTTP API is currently served. The historical
`/tokenomics/era-subsidy`, `/tokenomics/cumulative-supply`, and
`/tokenomics/is-zero` endpoints are proposals only.
