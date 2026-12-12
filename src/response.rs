//! 统一响应格式模块
//!
//! 定义 API 响应的标准格式，确保接口返回结构一致。

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;

/// 成功响应结构；业务错误由 AppError 单独转换为 HTTP 响应。
#[derive(Debug, Serialize)]
pub struct ApiResponse<T: Serialize> {
    /// 业务状态码，0 表示成功
    pub code: i32,
    /// 响应消息
    pub message: String,
    /// 响应数据
    pub data: Option<T>,
}

impl<T: Serialize> ApiResponse<T> {
    /// 创建成功响应
    pub fn success(data: T) -> Self {
        Self {
            code: 0,
            message: "success".to_string(),
            data: Some(data),
        }
    }
}

impl<T: Serialize> IntoResponse for ApiResponse<T> {
    fn into_response(self) -> axum::response::Response {
        (StatusCode::OK, Json(self)).into_response()
    }
}

/// 分页响应结构
#[derive(Debug, Serialize)]
pub struct PageResponse<T: Serialize> {
    /// 数据列表
    pub items: Vec<T>,
    /// 筛选后的总数量，不是当前页 items 的长度。
    pub total: usize,
    /// 每页数量
    pub limit: usize,
    /// 偏移量
    pub offset: usize,
}

impl<T: Serialize> PageResponse<T> {
    pub fn new(items: Vec<T>, total: usize, limit: usize, offset: usize) -> Self {
        Self {
            items,
            total,
            limit,
            offset,
        }
    }
}
