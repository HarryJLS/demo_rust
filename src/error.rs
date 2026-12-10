//! 统一错误处理模块
//!
//! 定义应用级错误类型，并实现到 HTTP 响应的转换。

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use thiserror::Error;

use crate::logging;

/// 应用错误枚举
#[derive(Debug, Error)]
pub enum AppError {
    /// 资源未找到
    #[error("Todo not found: {0}")]
    NotFound(String),

    /// 请求参数错误
    #[error("Invalid request: {0}")]
    BadRequest(String),

    /// 服务内部错误
    #[error("Internal server error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    /// 将 AppError 转换为 HTTP 响应
    fn into_response(self) -> Response {
        let (status, code, message) = match &self {
            AppError::NotFound(msg) => (StatusCode::NOT_FOUND, "NOT_FOUND", msg.clone()),
            AppError::BadRequest(msg) => (StatusCode::BAD_REQUEST, "BAD_REQUEST", msg.clone()),
            AppError::Internal(msg) => {
                // 内部错误记录日志，但不向客户端暴露详细信息
                logging::error!(error = %msg, "internal server error");
                return internal_error_response();
            }
        };

        let body = json!({
            "code": code,
            "message": message,
        });

        (status, Json(body)).into_response()
    }
}

/// 应用级 Result 类型别名
pub type AppResult<T> = Result<T, AppError>;

/// 业务内部错误与全局 panic 共用的 500 响应，确保不会泄露异常详情。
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
