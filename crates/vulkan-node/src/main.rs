mod block_store;

use axum::{
    extract::{DefaultBodyLimit, State},
    http::{Response, StatusCode},
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use block_store::BlockStore;
use serde::{Deserialize, Serialize};
use std::{
    error::Error,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{net::TcpListener, sync::Mutex};
use vulkan_core::{
    block::{Block, HEADER_SIZE},
    chain::{AcceptResult, Chain, ChainConfig, ChainSnapshot, ConsensusProfile},
    params::{
        v5_total_supply_units, BLOCK_SUBSIDY, COINBASE_MATURITY, HALF_LIFE, HALVING_INTERVAL,
        MAX_BLOCK_SIZE, MAX_MONEY, TARGET_SPACING, V5_EMISSION_ERA_BLOCKS, V5_INITIAL_SUBSIDY,
        V5_SUBSIDY_RETENTION_DENOMINATOR, V5_SUBSIDY_RETENTION_NUMERATOR,
    },
};
use vulkan_earth::{EarthMessage, EarthPool};

struct AppState {
    chain: Mutex<Chain>,
    earth_pool: Mutex<EarthPool>,
    storage: Option<Mutex<BlockStore>>,
    genesis: GenesisInfo,
    consensus_profile: ConsensusProfile,
    network: &'static str,
    started_at_unix: u64,
    started: Instant,
}

#[derive(Clone, Debug, Serialize)]
struct NodeStatus {
    node: NodeInfo,
    chain: ChainInfo,
    genesis: GenesisInfo,
    validation: ValidationInfo,
    consensus: ConsensusInfo,
    uptime_seconds: u64,
}

#[derive(Clone, Debug, Serialize)]
struct NodeInfo {
    name: &'static str,
    version: &'static str,
    network: &'static str,
    layer: &'static str,
    started_at_unix: u64,
}

#[derive(Clone, Debug, Serialize)]
struct ChainInfo {
    state: &'static str,
    height: u32,
    known_blocks: u64,
    tip_hash: String,
    tip_timestamp_unix: u64,
    target_decimal: String,
    next_target_decimal: Option<String>,
    proof_of_work_decimal: String,
    cumulative_work: String,
    emitted_units: u64,
    utxo_count: usize,
    utxo_set_hash: String,
    synchronization: &'static str,
    peer_count: Option<u32>,
    mempool_transactions: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
struct GenesisInfo {
    verified: bool,
    height: u32,
    hash: String,
    version: u32,
    previous_hash: String,
    merkle_root: String,
    timestamp_unix: u64,
    nonce: u64,
    target_decimal: String,
    target_hex: String,
    proof_of_work_decimal: String,
    proof_of_work_hex: String,
    block_work: String,
}

#[derive(Clone, Debug, Serialize)]
struct ValidationInfo {
    genesis_header: &'static str,
    subsequent_headers: &'static str,
    block_transactions: &'static str,
    scripts_and_utxo: &'static str,
    persistent_storage: &'static str,
    fork_choice_and_reorgs: &'static str,
    peer_network: &'static str,
    mining: &'static str,
    layer_two: &'static str,
}

#[derive(Clone, Debug, Serialize)]
struct ConsensusInfo {
    compatibility: &'static str,
    active_rule_set: &'static str,
    active_initial_subsidy_units: u64,
    active_emission_era_blocks: u32,
    active_subsidy_retention_numerator: u64,
    active_subsidy_retention_denominator: u64,
    active_asert_division: &'static str,
    header_size_bytes: usize,
    proof_of_work: &'static str,
    target_spacing_seconds: u32,
    asert_half_life_seconds: u32,
    coinbase_maturity_blocks: u32,
    max_block_size_bytes: usize,
    max_money_units: u64,
    oracle_initial_subsidy_units: u64,
    oracle_halving_interval_blocks: u32,
    oracle_asert_division: &'static str,
    v5_target_initial_subsidy_units: u64,
    v5_target_emission_era_blocks: u32,
    v5_target_subsidy_retention_numerator: u64,
    v5_target_subsidy_retention_denominator: u64,
    v5_target_final_supply_units: u64,
    v5_target_asert_division: &'static str,
}

#[derive(Deserialize)]
struct SubmitBlockRequest {
    block_hex: String,
}

#[derive(Serialize)]
struct SubmitBlockResponse {
    status: &'static str,
    reason: String,
    block_hash: String,
    active_tip_hash: String,
    active_height: u32,
}

#[derive(Deserialize)]
struct SubmitEarthTransactionRequest {
    transaction_hex: String,
}

#[derive(Serialize)]
struct SubmitEarthTransactionResponse {
    status: &'static str,
    txid: String,
    pending_transactions: usize,
}

#[derive(Serialize)]
struct EarthStatusResponse {
    network: &'static str,
    protocol_version: u16,
    pending_transactions: usize,
    serialized_bytes: usize,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: String,
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response<axum::body::Body> {
        (self.0, Json(ErrorResponse { error: self.1 })).into_response()
    }
}

fn app(
    chain: Chain,
    network: &'static str,
    storage: Option<BlockStore>,
) -> Result<Router, Box<dyn Error>> {
    let consensus_profile = chain.consensus_profile();
    let genesis = chain.genesis().clone();
    let genesis = genesis_info(&genesis);
    let started_at_unix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let state = Arc::new(AppState {
        chain: Mutex::new(chain),
        earth_pool: Mutex::new(EarthPool::default()),
        storage: storage.map(Mutex::new),
        genesis,
        consensus_profile,
        network,
        started_at_unix,
        started: Instant::now(),
    });
    Ok(Router::new()
        .route("/", get(dashboard))
        .route("/healthz", get(health))
        .route("/api/v1/status", get(status))
        .route("/api/v1/earth/status", get(earth_status))
        .route(
            "/api/v1/earth/transactions",
            axum::routing::post(submit_earth_transaction),
        )
        .route("/api/v1/blocks", axum::routing::post(submit_block))
        .layer(DefaultBodyLimit::max(
            MAX_BLOCK_SIZE.saturating_mul(2) + 4096,
        ))
        .with_state(state))
}

fn genesis_info(block: &Block) -> GenesisInfo {
    let header = &block.header;
    let hash = block.block_hash();
    GenesisInfo {
        verified: true,
        height: block.height(),
        hash: hex::encode(hash),
        version: header.version(),
        previous_hash: hex::encode(header.prev_hash()),
        merkle_root: hex::encode(header.merkle_root()),
        timestamp_unix: header.timestamp(),
        nonce: header.nonce(),
        target_decimal: header.target().to_string(),
        target_hex: hex::encode(header.target_bytes()),
        proof_of_work_decimal: header.pow_value().to_string(),
        proof_of_work_hex: hex::encode(hash),
        block_work: header.work().to_string(),
    }
}

fn node_status(
    state: &AppState,
    snapshot: ChainSnapshot,
    pending_transactions: usize,
) -> NodeStatus {
    let chain_state = if snapshot.height == 0 {
        "ready"
    } else {
        "active"
    };
    NodeStatus {
        node: NodeInfo {
            name: "Vulkan Bedrock Node",
            version: env!("CARGO_PKG_VERSION"),
            network: state.network,
            layer: "L1 Bedrock",
            started_at_unix: state.started_at_unix,
        },
        chain: ChainInfo {
            state: chain_state,
            height: snapshot.height,
            known_blocks: snapshot.known_blocks,
            tip_hash: hex::encode(snapshot.tip_hash),
            tip_timestamp_unix: snapshot.timestamp,
            target_decimal: snapshot.target.to_string(),
            next_target_decimal: snapshot.next_target.map(|target| target.to_string()),
            proof_of_work_decimal: snapshot.proof_of_work.to_string(),
            cumulative_work: snapshot.cumulative_work.to_string(),
            emitted_units: snapshot.emitted,
            utxo_count: snapshot.utxo_count,
            utxo_set_hash: hex::encode(snapshot.utxo_set_hash),
            synchronization: "peer-sync-not-implemented",
            peer_count: None,
            mempool_transactions: Some(pending_transactions as u64),
        },
        genesis: state.genesis.clone(),
        validation: ValidationInfo {
            genesis_header: "verified",
            subsequent_headers: "validated against known parent branches",
            block_transactions: "UTXO validation enabled",
            scripts_and_utxo: "P2PKH, OP_TRUE, and HTLC/CLTV supported; other scripts fail closed",
            persistent_storage: if state.storage.is_some() {
                "append-only block log; replayed on startup"
            } else {
                "disabled"
            },
            fork_choice_and_reorgs: "cumulative-work selection and reorganization",
            peer_network: "not-implemented",
            mining: "not-implemented",
            layer_two: "Earth local transaction pool enabled; Magma signed-state library only; P2P not implemented",
        },
        consensus: ConsensusInfo {
            compatibility: match state.consensus_profile {
                ConsensusProfile::Oracle => "oracle-compatible rules for regression testing",
                ConsensusProfile::V5 => "v5.0 rules active",
            },
            active_rule_set: match state.consensus_profile {
                ConsensusProfile::Oracle => "oracle",
                ConsensusProfile::V5 => "v5.0",
            },
            active_initial_subsidy_units: match state.consensus_profile {
                ConsensusProfile::Oracle => BLOCK_SUBSIDY,
                ConsensusProfile::V5 => V5_INITIAL_SUBSIDY,
            },
            active_emission_era_blocks: match state.consensus_profile {
                ConsensusProfile::Oracle => HALVING_INTERVAL,
                ConsensusProfile::V5 => V5_EMISSION_ERA_BLOCKS,
            },
            active_subsidy_retention_numerator: match state.consensus_profile {
                ConsensusProfile::Oracle => 1,
                ConsensusProfile::V5 => V5_SUBSIDY_RETENTION_NUMERATOR,
            },
            active_subsidy_retention_denominator: match state.consensus_profile {
                ConsensusProfile::Oracle => 2,
                ConsensusProfile::V5 => V5_SUBSIDY_RETENTION_DENOMINATOR,
            },
            active_asert_division: match state.consensus_profile {
                ConsensusProfile::Oracle => "truncated toward zero",
                ConsensusProfile::V5 => "Euclidean",
            },
            header_size_bytes: HEADER_SIZE,
            proof_of_work: "double-sha512",
            target_spacing_seconds: TARGET_SPACING,
            asert_half_life_seconds: HALF_LIFE,
            coinbase_maturity_blocks: COINBASE_MATURITY,
            max_block_size_bytes: MAX_BLOCK_SIZE,
            max_money_units: MAX_MONEY,
            oracle_initial_subsidy_units: BLOCK_SUBSIDY,
            oracle_halving_interval_blocks: HALVING_INTERVAL,
            oracle_asert_division: "truncated-toward-zero",
            v5_target_initial_subsidy_units: V5_INITIAL_SUBSIDY,
            v5_target_emission_era_blocks: V5_EMISSION_ERA_BLOCKS,
            v5_target_subsidy_retention_numerator: V5_SUBSIDY_RETENTION_NUMERATOR,
            v5_target_subsidy_retention_denominator: V5_SUBSIDY_RETENTION_DENOMINATOR,
            v5_target_final_supply_units: v5_total_supply_units(),
            v5_target_asert_division: "euclidean",
        },
        uptime_seconds: state.started.elapsed().as_secs(),
    }
}

async fn dashboard() -> Html<&'static str> {
    Html(include_str!("dashboard.html"))
}

async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
}

async fn status(State(state): State<Arc<AppState>>) -> Result<Json<NodeStatus>, ApiError> {
    let chain = state.chain.lock().await;
    let snapshot = chain
        .snapshot()
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error))?;
    let earth_pool = state.earth_pool.lock().await;
    Ok(Json(node_status(&state, snapshot, earth_pool.len())))
}

async fn earth_status(State(state): State<Arc<AppState>>) -> Json<EarthStatusResponse> {
    let earth_pool = state.earth_pool.lock().await;
    Json(EarthStatusResponse {
        network: state.network,
        protocol_version: vulkan_earth::PROTOCOL_VERSION,
        pending_transactions: earth_pool.len(),
        serialized_bytes: earth_pool.serialized_bytes(),
    })
}

async fn submit_earth_transaction(
    State(state): State<Arc<AppState>>,
    Json(request): Json<SubmitEarthTransactionRequest>,
) -> Result<Json<SubmitEarthTransactionResponse>, ApiError> {
    if request.transaction_hex.len() > MAX_BLOCK_SIZE.saturating_mul(2) {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "transaction_hex exceeds the maximum transaction size".to_owned(),
        ));
    }
    let message = EarthMessage::Transaction {
        transaction_hex: request.transaction_hex,
    };
    let transaction = message
        .decode_transaction()
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error))?
        .ok_or_else(|| {
            ApiError(
                StatusCode::BAD_REQUEST,
                "expected an Earth transaction message".to_owned(),
            )
        })?;
    let chain = state.chain.lock().await;
    let mut earth_pool = state.earth_pool.lock().await;
    let txid = vulkan_core::transaction_id(&transaction);
    let already_known = earth_pool.get(&txid).is_some();
    earth_pool
        .admit(&chain, transaction)
        .map_err(|error| ApiError(StatusCode::UNPROCESSABLE_ENTITY, error))?;
    Ok(Json(SubmitEarthTransactionResponse {
        status: if already_known {
            "DUPLICATE"
        } else {
            "ACCEPTED"
        },
        txid: hex::encode(txid),
        pending_transactions: earth_pool.len(),
    }))
}

async fn submit_block(
    State(state): State<Arc<AppState>>,
    Json(request): Json<SubmitBlockRequest>,
) -> Result<Json<SubmitBlockResponse>, ApiError> {
    if request.block_hex.len() > MAX_BLOCK_SIZE * 2 {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            "block_hex exceeds the maximum block size".to_owned(),
        ));
    }
    let raw = hex::decode(&request.block_hex)
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    let block = Block::from_bytes(&raw)
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
        .as_secs();
    let block_hash = hex::encode(block.block_hash());
    let mut chain = state.chain.lock().await;
    let result: AcceptResult = match &state.storage {
        Some(storage) => {
            let mut storage = storage.lock().await;
            chain.accept_block_with_persistence(block, now, |block| {
                storage.append(block).map_err(|error| error.to_string())
            })
        }
        None => chain.accept_block(block, now),
    };
    if result.status == vulkan_core::chain::AcceptStatus::StorageError {
        return Err(ApiError(StatusCode::INTERNAL_SERVER_ERROR, result.reason));
    }
    Ok(Json(SubmitBlockResponse {
        status: result.status.as_str(),
        reason: result.reason,
        block_hash,
        active_tip_hash: hex::encode(result.tip_hash),
        active_height: result.tip_height,
    }))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let network = std::env::var("VULKAN_NETWORK").unwrap_or_else(|_| "mainnet".to_owned());
    let (network_name, config) = match network.as_str() {
        "mainnet" => ("mainnet", ChainConfig::mainnet()),
        "regtest" => ("regtest", ChainConfig::regtest()),
        _ => {
            return Err(format!(
                "invalid VULKAN_NETWORK value {network:?}; expected mainnet or regtest"
            )
            .into())
        }
    };
    let bind = std::env::var("VULKAN_BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
    let address: SocketAddr = bind
        .parse()
        .map_err(|error| format!("invalid VULKAN_BIND value {bind:?}: {error}"))?;
    let config = config.map_err(std::io::Error::other)?;
    let mut chain = Chain::new(config).map_err(std::io::Error::other)?;
    let data_dir = std::env::var_os("VULKAN_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let path = PathBuf::from("./vulkan-data");
            if network_name == "mainnet" {
                path
            } else {
                path.join(network_name)
            }
        });
    let mut storage = BlockStore::open(&data_dir.join("blocks.dat"))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    storage.replay(&mut chain, now)?;
    let listener = TcpListener::bind(address).await?;
    println!("Vulkan status dashboard listening at http://{address}");
    println!(
        "Validated {network_name} genesis and restored height {}; block storage: {}",
        chain.tip().height(),
        data_dir.display()
    );
    axum::serve(listener, app(chain, network_name, Some(storage))?).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;
    use vulkan_core::chain::AcceptStatus;

    fn regtest_app() -> Router {
        app(
            Chain::new(ChainConfig::regtest().unwrap()).unwrap(),
            "regtest",
            None,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn dashboard_and_health_are_served() {
        let response = regtest_app()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .windows(b"Early chain integration".len())
            .any(|window| window == b"Early chain integration"));

        let response = regtest_app()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn status_reports_chain_snapshot_and_consensus_capabilities() {
        let response = regtest_app()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["chain"]["state"], "ready");
        assert_eq!(status["chain"]["height"], 0);
        assert_eq!(status["chain"]["known_blocks"], 1);
        assert_eq!(status["node"]["layer"], "L1 Bedrock");
        assert_eq!(status["consensus"]["active_rule_set"], "oracle");
        assert_eq!(status["chain"]["tip_hash"], status["genesis"]["hash"]);
        assert!(status["genesis"]["verified"].as_bool().unwrap());
        assert_eq!(
            status["validation"]["block_transactions"],
            "UTXO validation enabled"
        );
        assert_eq!(
            status["validation"]["fork_choice_and_reorgs"],
            "cumulative-work selection and reorganization"
        );
        assert_eq!(status["validation"]["persistent_storage"], "disabled");
    }

    #[tokio::test]
    async fn mainnet_status_reports_active_v5_consensus() {
        let app = app(
            Chain::new(ChainConfig::mainnet().unwrap()).unwrap(),
            "mainnet",
            None,
        )
        .unwrap();
        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["consensus"]["active_rule_set"], "v5.0");
        assert_eq!(
            status["consensus"]["active_initial_subsidy_units"],
            V5_INITIAL_SUBSIDY
        );
        assert_eq!(
            status["consensus"]["active_emission_era_blocks"],
            V5_EMISSION_ERA_BLOCKS
        );
        assert_eq!(status["consensus"]["active_asert_division"], "Euclidean");
    }

    #[tokio::test]
    async fn earth_endpoints_report_pool_and_reject_malformed_transactions() {
        let app = regtest_app();
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/earth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["network"], "regtest");
        assert_eq!(status["pending_transactions"], 0);

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/earth/transactions")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"transaction_hex":"not-hex"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn submitting_oracle_block_advances_live_status_and_duplicate_is_idempotent() {
        let request_body = serde_json::json!({
            "block_hex": serde_json::from_str::<serde_json::Value>(
                include_str!("../../../vectors/regtest_block.json")
            )
            .unwrap()["block_hex"]
                .as_str()
                .unwrap()
        })
        .to_string();
        let app = regtest_app();
        let request = || {
            Request::builder()
                .method("POST")
                .uri("/api/v1/blocks")
                .header("content-type", "application/json")
                .body(Body::from(request_body.clone()))
                .unwrap()
        };
        let response = app.clone().oneshot(request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["status"], AcceptStatus::Accepted.as_str());
        assert_eq!(result["active_height"], 1);

        let response = app.clone().oneshot(request()).await.unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let duplicate: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(duplicate["status"], AcceptStatus::Duplicate.as_str());
        assert_eq!(duplicate["active_height"], 1);

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["chain"]["state"], "active");
        assert_eq!(status["chain"]["height"], 1);
        assert_eq!(status["chain"]["known_blocks"], 2);
    }

    #[tokio::test]
    async fn dashboard_status_is_read_only() {
        let response = regtest_app()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    }
}
