//! Todo 相关的数据模型定义

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Todo 实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Todo {
    /// 唯一标识
    pub id: Uuid,
    /// 标题
    pub title: String,
    /// 描述（可选）
    pub description: Option<String>,
    /// 是否已完成
    pub completed: bool,
    /// 创建时间
    pub created_at: DateTime<Utc>,
    /// 更新时间
    pub updated_at: DateTime<Utc>,
}

impl Todo {
    /// 创建新的 Todo 实例
    pub fn new(title: String, description: Option<String>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            title,
            description,
            completed: false,
            created_at: now,
            updated_at: now,
        }
    }
}

/// 创建 Todo 请求体
#[derive(Debug, Deserialize)]
pub struct CreateTodoRequest {
    /// 标题（必填）
    pub title: String,
    /// 描述（可选）
    pub description: Option<String>,
}

/// 更新 Todo 请求体，所有字段均为可选
#[derive(Debug, Deserialize)]
pub struct UpdateTodoRequest {
    pub title: Option<String>,
    pub description: Option<String>,
    pub completed: Option<bool>,
}

/// 列表查询参数
#[derive(Debug, Deserialize, Default)]
pub struct ListTodoQuery {
    /// 按完成状态过滤
    pub completed: Option<bool>,
    /// 每页数量，默认 20
    pub limit: Option<usize>,
    /// 偏移量，默认 0
    pub offset: Option<usize>,
}
