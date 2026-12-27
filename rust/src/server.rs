use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream, StreamExt};
use serde::Deserialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, RwLock};
use uuid::Uuid;

use crate::mcp::{McpHandler, SERVER_NAME, SERVER_VERSION};

#[derive(Clone)]
pub struct AppState {
    pub handler: McpHandler,
    pub sessions: Arc<RwLock<HashMap<String, mpsc::Sender<String>>>>,
}

#[derive(Debug, Deserialize)]
pub struct SessionQuery {
    pub session_id: String,
}

pub fn build_router(handler: McpHandler) -> Router {
    let state = AppState {
        handler,
        sessions: Arc::new(RwLock::new(HashMap::new())),
    };

    Router::new()
        .route("/health", get(health_handler))
        .route("/sse", get(sse_handler))
        .route("/messages", post(messages_handler))
        .route("/messages/", post(messages_handler))
        .route("/mcp", post(streamable_http_handler))
        .with_state(state)
}

async fn health_handler() -> impl IntoResponse {
    Json(serde_json::json!({
        "status": "ok",
        "server": SERVER_NAME,
        "version": SERVER_VERSION
    }))
}

async fn sse_handler(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let session_id = Uuid::new_v4().to_string();
    let (tx, rx) = mpsc::channel::<String>(64);

    state.sessions.write().await.insert(session_id.clone(), tx);

    let endpoint_event = stream::once(async move {
        Ok::<Event, Infallible>(
            Event::default()
                .event("endpoint")
                .data(format!("/messages/?session_id={session_id}")),
        )
    });

    let message_stream = stream::unfold(rx, |mut rx| async move {
        let data = rx.recv().await?;
        Some((
            Ok::<Event, Infallible>(Event::default().event("message").data(data)),
            rx,
        ))
    });

    Sse::new(endpoint_event.chain(message_stream)).keep_alive(KeepAlive::default())
}

async fn messages_handler(
    State(state): State<AppState>,
    Query(query): Query<SessionQuery>,
    body: String,
) -> impl IntoResponse {
    let tx = {
        let sessions = state.sessions.read().await;
        sessions.get(&query.session_id).cloned()
    };

    let Some(tx) = tx else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "Unknown session_id" })),
        )
            .into_response();
    };

    if let Some(resp) = state.handler.handle_raw_json(&body).await {
        if let Ok(json_str) = serde_json::to_string(&resp) {
            if tx.send(json_str).await.is_err() {
                state.sessions.write().await.remove(&query.session_id);
                return (
                    StatusCode::GONE,
                    Json(serde_json::json!({ "error": "SSE session closed" })),
                )
                    .into_response();
            }
        }
    }

    StatusCode::ACCEPTED.into_response()
}

async fn streamable_http_handler(
    State(state): State<AppState>,
    body: String,
) -> impl IntoResponse {
    match state.handler.handle_raw_json(&body).await {
        Some(resp) => (StatusCode::OK, Json(resp)).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

/// Run the MCP server over newline-delimited JSON-RPC 2.0 on stdin/stdout.
pub async fn run_stdio(handler: McpHandler) -> std::io::Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handler.handle_raw_json(trimmed).await {
            let mut out = serde_json::to_string(&resp)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            out.push('\n');
            stdout.write_all(out.as_bytes()).await?;
            stdout.flush().await?;
        }
    }
    Ok(())
}
