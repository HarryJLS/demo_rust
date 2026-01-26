//! Todo 应用入口
//!
//! 基于 Axum 框架的 RESTful API 服务，提供 Todo 列表的增删改查功能。

mod error;
mod handler;
mod model;
mod response;
mod store;

use axum::Router;
use handler::todo_routes;
use store::TodoStore;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() {
    // 初始化日志订阅器，支持通过 RUST_LOG 环境变量配置日志级别
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "demo_rust=debug,tower_http=debug".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    // 初始化内存存储
    let store = TodoStore::new();

    // 构建路由，所有接口挂载到 /api/v1 前缀下
    let app = Router::new()
        .nest("/api/v1", todo_routes())
        .with_state(store);

    // 绑定端口并启动服务
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8080").await.unwrap();
    tracing::info!("Server listening on {}", listener.local_addr().unwrap());

    axum::serve(listener, app).await.unwrap();
}
