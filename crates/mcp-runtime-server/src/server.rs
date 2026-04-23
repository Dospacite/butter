use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::routing::any_service;
use parking_lot::Mutex;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::RuntimeMcpContext;
use crate::tools::RuntimeMcpService;

pub struct RuntimeMcpServer {
    url: String,
    shutdown: CancellationToken,
    server_task: Mutex<Option<JoinHandle<()>>>,
}

impl RuntimeMcpServer {
    pub async fn start(context: Arc<RuntimeMcpContext>) -> Result<Self> {
        let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .await
            .context("failed to bind Butter runtime MCP server")?;
        let address = listener
            .local_addr()
            .context("failed to read Butter runtime MCP server address")?;
        let shutdown = CancellationToken::new();
        let mut config = StreamableHttpServerConfig::default();
        config.json_response = true;
        config.stateful_mode = true;
        config.cancellation_token = shutdown.clone();
        config.allowed_hosts = vec![
            "127.0.0.1".to_owned(),
            "localhost".to_owned(),
            format!("127.0.0.1:{}", address.port()),
            format!("localhost:{}", address.port()),
        ];
        let http_service = StreamableHttpService::new(
            move || Ok(RuntimeMcpService::new(context.clone())),
            Arc::new(LocalSessionManager::default()),
            config,
        );
        let app = Router::new().route_service("/mcp", any_service(http_service));
        let cancelled = shutdown.clone();
        let server_task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(cancelled.cancelled_owned())
                .await;
        });

        Ok(Self {
            url: format!("http://127.0.0.1:{}/mcp", address.port()),
            shutdown,
            server_task: Mutex::new(Some(server_task)),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub async fn stop(&self) {
        self.shutdown.cancel();
        if let Some(server_task) = self.server_task.lock().take() {
            let _ = server_task.await;
        }
    }
}
