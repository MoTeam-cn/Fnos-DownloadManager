//! `GET /api/events` — Server-Sent Events (Bearer-protected; no cookies, no JWT in URLs).
//! First frame is always `event: snapshot` (full Snapshot); then `event: delta` frames
//! ({upsert, remove, engine, stats}) at <=1s when something changed; a comment heartbeat is
//! emitted every 15s. The browser reconnects and refetches `/api/snapshot` on drops.

use std::convert::Infallible;

use axum::extract::State;
use axum::http::{HeaderName, HeaderValue};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::hub::HEARTBEAT_INTERVAL;
use crate::state::AppState;
use crate::tasks::{fetch_snapshot, Snapshot};

pub async fn events(State(state): State<AppState>) -> impl IntoResponse {
    let (mut rx, guard) = state.hub.subscribe();
    let mut shutdown = state.hub.shutdown_receiver();
    let snapshot = match fetch_snapshot(&state).await {
        Ok(snapshot) => snapshot,
        Err(error) => {
            tracing::warn!(error = %error, "SSE initial snapshot unavailable; sending empty snapshot");
            Snapshot {
                tasks: Vec::new(),
                engine: Some(state.engine.engine_info()),
                server_time: Some(crate::clock::format_rfc3339(state.clock.now_unix())),
            }
        }
    };
    let (tx, out_rx) = mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        // The guard decrements the hub subscriber count when this task ends.
        let _guard = guard;
        if *shutdown.borrow() {
            return;
        }
        let Ok(first) = Event::default().event("snapshot").json_data(&snapshot) else {
            return;
        };
        if tx.send(Ok(first)).await.is_err() {
            return;
        }
        let mut heartbeat = tokio::time::interval(HEARTBEAT_INTERVAL);
        heartbeat.tick().await; // consume the immediate tick
        heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                message = rx.recv() => match message {
                    Ok(delta) => {
                        let Ok(event) = Event::default().event("delta").json_data(&delta) else {
                            continue;
                        };
                        if tx.send(Ok(event)).await.is_err() {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                },
                // The client disconnected: drop the subscriber guard immediately instead of
                // waiting for the next heartbeat send to fail.
                _ = tx.closed() => break,
                // Server shutdown: end the SSE response so axum can finish graceful shutdown.
                _ = shutdown.changed() => break,
                _ = heartbeat.tick() => {
                    if tx.send(Ok(Event::default().comment("heartbeat"))).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut response = Sse::new(ReceiverStream::new(out_rx)).into_response();
    response.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}
