//! axum 应用及可复用的日志、请求链路工具。

mod error;
pub mod exception;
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
    with_global_middleware(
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
            .with_state(TodoStore::new()),
    )
}

/// 复用应用级中间件：链路在外、异常捕获在内，保证 panic 响应也有 traceId。
pub fn with_global_middleware(app: Router) -> Router {
    app.layer(middleware::from_fn(exception::middleware))
        .layer(middleware::from_fn(request_trace::middleware))
}
