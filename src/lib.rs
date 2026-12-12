//! axum 应用及可复用的日志、请求链路工具。

pub mod common;
mod error;
mod handler;
mod model;
mod response;
mod store;

#[cfg(test)]
mod tests;

use axum::{response::Html, routing::get, Json, Router};
use handler::todo_routes;
use store::TodoStore;

// 库的已有调用入口也统一指向 common 中的实现。
pub use common::{exception, logging, request_trace, with_global_middleware};

/// 构建应用；所有路由（包括框架错误和 404）均经过日志与链路中间件。
/// 每次调用创建独立的内存存储，同一个 Router 的克隆共享该存储。
pub fn app() -> Router {
    with_global_middleware(
        Router::new()
            .route(
                "/",
                // 页面在编译时嵌入二进制，修改 HTML 后需重新编译服务。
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
