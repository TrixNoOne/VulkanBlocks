use axum::{
    extract::State,
    http::StatusCode,
    response::{Html, IntoResponse},
    routing::get,
    Json, Router,
};
use serde::Serialize;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{error::Error, net::SocketAddr, sync::Arc};
use tokio::net::TcpListener;
use vulkan_core::{
    genesis::verified_mainnet_genesis_header,
    params::{
        genesis_pow_limit, BLOCK_SUBSIDY, COINBASE_MATURITY, HALF_LIFE, HALVING_INTERVAL,
        MAX_BLOCK_SIZE, MAX_MONEY, TARGET_SPACING,
    },
};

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
    started_at_unix: u64,
}

#[derive(Clone, Debug, Serialize)]
struct ChainInfo {
    state: &'static str,
    height: u32,
    known_blocks: u64,
    tip_hash: String,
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
    header_size_bytes: usize,
    proof_of_work: &'static str,
    target_spacing_seconds: u32,
    asert_half_life_seconds: u32,
    genesis_pow_limit_decimal: String,
    coinbase_maturity_blocks: u32,
    max_block_size_bytes: usize,
    max_money_units: u64,
    oracle_initial_subsidy_units: u64,
    oracle_halving_interval_blocks: u32,
    oracle_asert_division: &'static str,
    v5_target_initial_subsidy_units: u64,
    v5_target_emission_era_blocks: u32,
    v5_target_asert_division: &'static str,
}

struct AppState {
    status: NodeStatus,
    started: Instant,
}

fn node_status() -> Result<NodeStatus, Box<dyn Error>> {
    let genesis = verified_mainnet_genesis_header()?;
    let hash = genesis.hash();
    let started_at_unix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    Ok(NodeStatus {
        node: NodeInfo {
            name: "Vulkan Rust Node",
            version: env!("CARGO_PKG_VERSION"),
            network: "mainnet",
            started_at_unix,
        },
        chain: ChainInfo {
            state: "genesis-only",
            height: genesis.height(),
            known_blocks: 1,
            tip_hash: hex::encode(hash),
            synchronization: "not-implemented",
            peer_count: None,
            mempool_transactions: None,
        },
        genesis: GenesisInfo {
            verified: true,
            height: genesis.height(),
            hash: hex::encode(hash),
            version: genesis.version(),
            previous_hash: hex::encode(genesis.prev_hash()),
            merkle_root: hex::encode(genesis.merkle_root()),
            timestamp_unix: genesis.timestamp(),
            nonce: genesis.nonce(),
            target_decimal: genesis.target().to_string(),
            target_hex: hex::encode(genesis.target_bytes()),
            proof_of_work_decimal: genesis.pow_value().to_string(),
            proof_of_work_hex: hex::encode(hash),
            block_work: genesis.work().to_string(),
        },
        validation: ValidationInfo {
            genesis_header: "verified",
            subsequent_headers: "not-implemented",
            block_transactions: "not-implemented",
            scripts_and_utxo: "not-implemented",
            persistent_storage: "not-implemented",
            fork_choice_and_reorgs: "not-implemented",
            peer_network: "not-implemented",
            mining: "not-implemented",
            layer_two: "not-implemented",
        },
        consensus: ConsensusInfo {
            compatibility: "oracle-compatible primitives; differs from v5.0 targets",
            header_size_bytes: vulkan_core::block::HEADER_SIZE,
            proof_of_work: "double-sha512",
            target_spacing_seconds: TARGET_SPACING,
            asert_half_life_seconds: HALF_LIFE,
            genesis_pow_limit_decimal: genesis_pow_limit().to_string(),
            coinbase_maturity_blocks: COINBASE_MATURITY,
            max_block_size_bytes: MAX_BLOCK_SIZE,
            max_money_units: MAX_MONEY,
            oracle_initial_subsidy_units: BLOCK_SUBSIDY,
            oracle_halving_interval_blocks: HALVING_INTERVAL,
            oracle_asert_division: "truncated-toward-zero",
            v5_target_initial_subsidy_units: 1_268_000_000,
            v5_target_emission_era_blocks: 788_400,
            v5_target_asert_division: "euclidean",
        },
        uptime_seconds: 0,
    })
}

fn app(initial_status: NodeStatus) -> Router {
    Router::new()
        .route("/", get(dashboard))
        .route("/healthz", get(health))
        .route("/api/v1/status", get(status))
        .with_state(Arc::new(AppState {
            status: initial_status,
            started: Instant::now(),
        }))
}

async fn dashboard() -> Html<&'static str> {
    Html(include_str!("dashboard.html"))
}

async fn health() -> impl IntoResponse {
    (StatusCode::OK, Json(serde_json::json!({"status": "ok"})))
}

async fn status(State(state): State<Arc<AppState>>) -> Json<NodeStatus> {
    let mut status = state.status.clone();
    status.uptime_seconds = state.started.elapsed().as_secs();
    Json(status)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let bind = std::env::var("VULKAN_BIND").unwrap_or_else(|_| "0.0.0.0:8080".to_owned());
    let address: SocketAddr = bind
        .parse()
        .map_err(|error| format!("invalid VULKAN_BIND value {bind:?}: {error}"))?;
    let status = node_status()?;
    let listener = TcpListener::bind(address).await?;
    println!("Vulkan dashboard listening at http://{address}");
    println!(
        "Node state: {} (read-only; no chain sync or transaction validation)",
        status.chain.state
    );
    axum::serve(listener, app(status)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn dashboard_and_health_are_served() {
        let response = app(node_status().unwrap())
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
            .windows(b"Genesis-only prototype.".len())
            .any(|window| window == b"Genesis-only prototype."));

        let response = app(node_status().unwrap())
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
    async fn api_reports_verified_genesis_without_faking_chain_state() {
        let response = app(node_status().unwrap())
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
        assert_eq!(status["chain"]["state"], "genesis-only");
        assert_eq!(status["chain"]["height"], 0);
        assert_eq!(status["chain"]["known_blocks"], 1);
        assert_eq!(status["chain"]["tip_hash"], status["genesis"]["hash"]);
        assert_eq!(status["chain"]["peer_count"], serde_json::Value::Null);
        assert!(status["genesis"]["verified"].as_bool().unwrap());
        assert_eq!(
            status["validation"]["block_transactions"],
            "not-implemented"
        );
        assert_eq!(
            status["consensus"]["v5_target_initial_subsidy_units"],
            1_268_000_000u64
        );

        let response = app(node_status().unwrap())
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
