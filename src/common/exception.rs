//! 全局请求异常捕获。将请求处理期间的 unwinding panic 转为统一 HTTP 500。
//!
//! 请求链路中间件应包在本中间件外层，以便异常日志和响应关联 traceId。
//! 范围为响应生成前的请求 future；已开始发送的流式响应、新建任务的 JoinError
//! 以及 panic=abort 需要调用方另行处理。捕获 panic 不会回滚已完成的数据操作。

use std::{any::Any, panic::AssertUnwindSafe};

use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use futures_util::FutureExt;
use serde_json::json;

use super::logging;

/// 覆盖 handler、参数提取和内层中间件中的同步及异步 panic。
pub async fn middleware(request: Request, next: Next) -> Response {
    // 连 next.run 的构造也放入被保护的 future 中，捕获任一 poll 发生的 panic。
    // AssertUnwindSafe 仅允许设置捕获边界，并不保证 panic 后业务状态已恢复。
    match AssertUnwindSafe(async move { next.run(request).await })
        .catch_unwind()
        .await
    {
        Ok(response) => response,
        Err(payload) => {
            logging::error!(
                panic_message = panic_message(payload.as_ref()),
                "request panicked"
            );
            internal_error_response()
        }
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<String>() {
        message.as_str()
    } else if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else {
        "non-string panic payload"
    }
}

/// 全局异常和业务内部错误共用的固定 500 响应。
pub(crate) fn internal_error_response() -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(json!({
            "code": "INTERNAL_ERROR",
            "message": "Internal server error",
        })),
    )
        .into_response()
}
