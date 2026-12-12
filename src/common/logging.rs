//! 统一日志入口。业务代码通过 `logging::info!` 等宏输出结构化日志。

use std::error::Error;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

pub use tracing::{debug, error, info, trace, warn};

/// 启动时调用一次。RUST_LOG 设置过滤规则，LOG_FORMAT 支持 text（默认）或 json。
pub fn init() -> Result<(), Box<dyn Error + Send + Sync>> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(value) => EnvFilter::try_new(value)?,
        Err(std::env::VarError::NotPresent) => EnvFilter::try_new("info")?,
        Err(error) => return Err(error.into()),
    };
    let registry = tracing_subscriber::registry().with(filter);
    match std::env::var("LOG_FORMAT").as_deref() {
        Ok("json") => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    // 将请求及嵌套任务的 span 字段一并输出，便于按 trace_id 检索。
                    .with_current_span(true)
                    .with_span_list(true)
                    .with_writer(std::io::stderr)
                    .with_ansi(false),
            )
            .try_init()?,
        Ok("text") | Err(std::env::VarError::NotPresent) => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(false),
            )
            .try_init()?,
        _ => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "LOG_FORMAT must be text or json",
            )
            .into());
        }
    }
    Ok(())
}
