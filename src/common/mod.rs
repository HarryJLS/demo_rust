//! 公共基础设施：统一日志、请求链路和全局异常处理。
//! 此层不依赖业务 handler、model 或 store。

pub mod exception;
pub mod logging;
pub mod request_trace;

use axum::{middleware, Router};

/// 公共中间件的统一入口：链路在外、异常捕获在内，panic 响应也保留 traceId。
pub fn with_global_middleware(app: Router) -> Router {
    // 后添加的 layer 在外层先执行，使异常日志和兜底响应都处于请求链路内。
    app.layer(middleware::from_fn(exception::middleware))
        .layer(middleware::from_fn(request_trace::middleware))
}
