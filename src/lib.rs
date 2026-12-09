//! axum 应用及可复用的日志、请求链路工具。

mod error;
mod handler;
pub mod logging;
mod model;
pub mod request_trace;
mod response;
mod store;

#[cfg(test)]
mod tests;

use axum::{middleware, response::Html, routing::get, Json, Router};
use handler::todo_routes;
use store::TodoStore;

/// 构建应用；所有路由（包括框架错误和 404）均经过日志与链路中间件。
pub fn app() -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../static/index.html")) }),
        )
        .route(
            "/health",
            get(|| async { Json(serde_json::json!({ "status": "ok" })) }),
        )
        .nest("/api/v1", todo_routes())
        .with_state(TodoStore::new())
        .layer(middleware::from_fn(request_trace::middleware))
}
