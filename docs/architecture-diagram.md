# Vulkan Rust Architecture and Oracle Transition

This diagram describes the checked-in implementation, not the full protocol
target. Solid arrows indicate active calls or data flow. Dotted arrows indicate
test/fixture use or a planned integration. Peer listeners and Magma settlement
are not implemented.

```mermaid
flowchart TD
  subgraph group_node["Bedrock Node"]
    node_node_api["Node HTTP API<br/>[vulkan-node/src/main.rs]"]
    node_dashboard["Dashboard<br/>[vulkan-node/src/dashboard.html]"]
    node_status["Status and Health<br/>[vulkan-node/src/main.rs]"]
    node_block_ingestion["Block Ingestion<br/>[vulkan-node/src/main.rs]"]
    node_earth_api["Earth HTTP API<br/>[vulkan-node/src/main.rs]"]
    node_block_store[("Append-only Block Journal<br/>[vulkan-node/src/block_store.rs]")]
  end

  subgraph group_consensus["Bedrock Consensus Core"]
    node_active_chain["Chain, UTXOs, Fork Choice<br/>[vulkan-core/src/chain.rs]"]
    node_transaction_format["Transaction Encoding<br/>[vulkan-core/src/lib.rs]"]
    node_block_rules["Headers, PoW, Merkle<br/>[vulkan-core/src/block.rs]"]
    node_difficulty["Oracle and v5 ASERT<br/>[vulkan-core/src/difficulty.rs]"]
    node_consensus_params["Consensus Parameters<br/>[vulkan-core/src/params.rs]"]
    node_genesis["Genesis Validation<br/>[vulkan-core/src/genesis.rs]"]
    node_scripts["Script Validation<br/>[vulkan-core/src/script.rs]"]
    node_addresses["Address Encoding<br/>[vulkan-core/src/address.rs]"]
  end

  subgraph group_layers["Layer 2 Foundations"]
    node_earth_pool["Earth Bounded Transaction Pool<br/>[vulkan-earth/src/lib.rs]"]
    node_magma_channels["Magma Signed Channel State<br/>[vulkan-magma/src/lib.rs]"]
    node_p2p_codec["Bounded P2P Frame Codec<br/>[vulkan-p2p/src/lib.rs]"]
  end

  subgraph group_client["Wallet"]
    node_wallet_cli["Wallet CLI<br/>[vulkan-wallet/src/main.rs]"]
    node_wallet_keystore[("Encrypted Keystore and Signer<br/>[vulkan-wallet/src/lib.rs]")]
  end

  subgraph group_oracle["Legacy Python Reference and Tests"]
    node_oracle_chain["Reference Chain<br/>[reference/core/chain.py]"]
    node_oracle_block["Blocks and PoW<br/>[reference/core/block.py]"]
    node_oracle_difficulty["Legacy ASERT<br/>[reference/core/difficulty.py]"]
    node_oracle_genesis["Genesis<br/>[reference/core/genesis.py]"]
    node_oracle_params["Legacy Parameters<br/>[reference/core/params.py]"]
    node_oracle_scripts["Scripts<br/>[reference/core/script.py]"]
    node_oracle_addresses["Addresses<br/>[reference/core/address.py]"]
    node_oracle_transactions["Transactions<br/>[reference/core/tx.py]"]
    node_oracle_storage[("SQLite Reference Storage<br/>[reference/core/storage.py]")]
    node_oracle_tests["Oracle Test Suite<br/>[reference/tests/]"]
    node_shared_vectors[("Shared JSON Vectors<br/>[vectors/]")]
    node_python_bridge["Optional PyO3 Compatibility Bridge<br/>[vulkan-core/src/lib.rs]"]
  end

  node_operator(("Node Operator"))
  node_http_client(("HTTP Client"))
  node_wallet_user(("Wallet User"))
  node_test_runner(("Rust and Python Test Runners"))

  node_operator -->|"starts Rust node"| node_node_api
  node_node_api -->|"GET /"| node_dashboard
  node_node_api -->|"GET status/health"| node_status
  node_node_api -->|"POST block"| node_block_ingestion
  node_node_api -->|"Earth status / submit"| node_earth_api
  node_http_client -->|"reads dashboard/status"| node_dashboard
  node_http_client -->|"submits blocks"| node_block_ingestion
  node_http_client -->|"submits transactions"| node_earth_api
  node_block_ingestion -->|"validates and commits"| node_active_chain
  node_block_ingestion -->|"durably appends"| node_block_store
  node_block_store -->|"replays and validates"| node_active_chain
  node_status -->|"reports snapshot"| node_active_chain
  node_earth_api -->|"admits locally"| node_earth_pool
  node_earth_pool -->|"validates spends at next height"| node_active_chain
  node_active_chain -->|"checks structure and PoW"| node_block_rules
  node_block_rules -->|"encodes txs"| node_transaction_format
  node_active_chain -->|"computes branch targets"| node_difficulty
  node_difficulty -->|"uses limits and timing"| node_consensus_params
  node_active_chain -->|"validates scripts"| node_scripts
  node_active_chain -.->|"loads configured genesis"| node_genesis
  node_wallet_user -->|"wallet commands"| node_wallet_cli
  node_wallet_cli -->|"creates, opens, signs"| node_wallet_keystore
  node_wallet_cli -.->|"derives address"| node_addresses

  node_earth_pool -.->|"message schema uses"| node_p2p_codec
  node_magma_channels -.->|"message schema uses"| node_p2p_codec
  node_magma_channels -.->|"builds HTLC scripts"| node_scripts
  node_magma_channels -.->|"funding and settlement not wired"| node_active_chain

  node_test_runner -->|"runs Rust unit tests"| node_active_chain
  node_test_runner -->|"runs legacy tests"| node_oracle_tests
  node_oracle_tests -->|"checks reference behavior"| node_oracle_chain
  node_oracle_chain -->|"validates blocks"| node_oracle_block
  node_oracle_chain -->|"computes targets"| node_oracle_difficulty
  node_oracle_chain -->|"loads genesis"| node_oracle_genesis
  node_oracle_chain -->|"uses legacy rules"| node_oracle_params
  node_oracle_chain -->|"validates spends"| node_oracle_scripts
  node_oracle_chain -->|"persists test state"| node_oracle_storage
  node_oracle_block -->|"serializes transactions"| node_oracle_transactions
  node_oracle_difficulty -->|"uses legacy rules"| node_oracle_params
  node_oracle_scripts -->|"checks tx data"| node_oracle_transactions
  node_oracle_addresses -->|"uses network rules"| node_oracle_params
  node_oracle_storage -->|"stores UTXOs"| node_oracle_transactions
  node_shared_vectors -.->|"consumed by Rust tests"| node_active_chain
  node_shared_vectors -.->|"consumed by Python tests"| node_oracle_tests
  node_python_bridge -.->|"optional binary module; not used by node"| node_test_runner

  click node_node_api "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/main.rs"
  click node_dashboard "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/dashboard.html"
  click node_status "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/main.rs"
  click node_block_ingestion "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/main.rs"
  click node_earth_api "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/main.rs"
  click node_block_store "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-node/src/block_store.rs"
  click node_active_chain "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/chain.rs"
  click node_transaction_format "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/lib.rs"
  click node_block_rules "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/block.rs"
  click node_difficulty "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/difficulty.rs"
  click node_consensus_params "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/params.rs"
  click node_genesis "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/genesis.rs"
  click node_scripts "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/script.rs"
  click node_addresses "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/address.rs"
  click node_earth_pool "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-earth/src/lib.rs"
  click node_magma_channels "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-magma/src/lib.rs"
  click node_p2p_codec "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-p2p/src/lib.rs"
  click node_wallet_cli "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-wallet/src/main.rs"
  click node_wallet_keystore "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-wallet/src/lib.rs"
  click node_oracle_chain "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/chain.py"
  click node_oracle_block "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/block.py"
  click node_oracle_difficulty "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/difficulty.py"
  click node_oracle_genesis "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/genesis.py"
  click node_oracle_params "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/params.py"
  click node_oracle_scripts "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/script.py"
  click node_oracle_addresses "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/address.py"
  click node_oracle_transactions "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/tx.py"
  click node_oracle_storage "https://github.com/TrixNoOne/VulkanBlocks/blob/main/reference/core/storage.py"
  click node_oracle_tests "https://github.com/TrixNoOne/VulkanBlocks/tree/main/reference/tests"
  click node_shared_vectors "https://github.com/TrixNoOne/VulkanBlocks/tree/main/vectors"
  click node_python_bridge "https://github.com/TrixNoOne/VulkanBlocks/blob/main/crates/vulkan-core/src/lib.rs"

  classDef toneNeutral fill:#f8fafc,stroke:#334155,stroke-width:1.5px,color:#0f172a
  classDef toneBlue fill:#dbeafe,stroke:#2563eb,stroke-width:1.5px,color:#172554
  classDef toneAmber fill:#fef3c7,stroke:#d97706,stroke-width:1.5px,color:#78350f
  classDef toneMint fill:#dcfce7,stroke:#16a34a,stroke-width:1.5px,color:#14532d
  classDef toneRose fill:#ffe4e6,stroke:#e11d48,stroke-width:1.5px,color:#881337
  classDef toneIndigo fill:#e0e7ff,stroke:#4f46e5,stroke-width:1.5px,color:#312e81
  classDef toneTeal fill:#ccfbf1,stroke:#0f766e,stroke-width:1.5px,color:#134e4a

  class node_node_api,node_dashboard,node_status,node_block_ingestion,node_earth_api,node_block_store,node_http_client,node_operator toneBlue
  class node_active_chain,node_transaction_format,node_block_rules,node_difficulty,node_consensus_params,node_genesis,node_scripts,node_addresses toneAmber
  class node_earth_pool,node_magma_channels,node_p2p_codec toneMint
  class node_wallet_cli,node_wallet_keystore,node_wallet_user toneRose
  class node_oracle_chain,node_oracle_block,node_oracle_difficulty,node_oracle_genesis,node_oracle_params,node_oracle_scripts,node_oracle_addresses,node_oracle_transactions,node_oracle_storage,node_oracle_tests,node_shared_vectors,node_python_bridge,node_test_runner toneIndigo
```

## Oracle retirement status

Rust is the production application path and builds without Python by default.
The optional PyO3 extension exists only for Python interoperability. Python
remains useful as a legacy consensus reference and source of some shared
vectors; it is not the authority for Rust mainnet's v5.0 profile.

Retire the oracle incrementally, not by deleting the tests:

1. Keep each shared vector executable from Rust and run it in required CI.
2. Port scenario, storage, and edge-case checks that are still Python-only.
3. Generate or independently review v5.0 vectors; do not compare mainnet
   consensus to legacy regtest expectations.
4. Once parity gaps are closed and downstream Python users are migrated,
   remove the optional PyO3 bridge and archive the reference tests.

Current gaps include incomplete Rust scenario coverage, the Python-only
SQLite/storage suite, and no live Earth/Magma peer tests. Do not remove the
Python reference or present full parity as complete until these are resolved.
