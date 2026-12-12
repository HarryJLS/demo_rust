//! Todo 应用入口
//!
//! 基于 Axum 框架的 RESTful API 服务，提供 Todo 列表的增删改查功能。

use demo_rust::{app, common::logging};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    logging::init()?;

    let address = std::env::var("APP_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&address).await?;
    logging::info!(address = %listener.local_addr()?, "服务已启动");

    axum::serve(listener, app())
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        logging::error!(%error, "无法监听退出信号");
        // 监听失败不代表收到退出请求；保持等待，避免意外触发优雅退出。
        std::future::pending::<()>().await;
    }
    logging::info!("正在关闭服务");
}
