//! 内存存储实现
//!
//! 使用 HashMap + RwLock 实现线程安全的内存缓存存储。

use crate::error::{AppError, AppResult};
use crate::model::{CreateTodoRequest, ListTodoQuery, Todo, UpdateTodoRequest};
use chrono::Utc;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use uuid::Uuid;

/// 校验标题：非空，并去掉首尾空白
fn validate_title(title: String) -> AppResult<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(AppError::BadRequest("title must not be empty".to_string()));
    }
    if trimmed.len() == title.len() {
        Ok(title)
    } else {
        Ok(trimmed.to_string())
    }
}

/// Todo 内存存储
///
/// 使用 Arc<RwLock<HashMap>> 实现线程安全的共享状态，
/// 支持多个请求并发读取，写入时独占锁。
/// 克隆存储只克隆共享句柄；数据不持久化，重启后清空。
/// 所有操作同步完成，持锁期间不执行 await；锁中毒转换为内部错误。
#[derive(Debug, Clone, Default)]
pub struct TodoStore {
    inner: Arc<RwLock<HashMap<Uuid, Todo>>>,
}

impl TodoStore {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// 创建新的 Todo
    pub fn create(&self, req: CreateTodoRequest) -> AppResult<Todo> {
        let todo = Todo::new(validate_title(req.title)?, req.description);
        let mut store = self
            .inner
            .write()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        store.insert(todo.id, todo.clone());
        Ok(todo)
    }

    /// 根据 ID 获取 Todo
    pub fn get(&self, id: Uuid) -> AppResult<Todo> {
        let store = self
            .inner
            .read()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        store
            .get(&id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("Todo with id {} not found", id)))
    }

    /// 查询 Todo 列表
    ///
    /// 先按完成状态过滤，再按创建时间和 ID 倒序排序，最后分页。
    /// 返回值的第二项为筛选后的总数，不受分页影响。
    pub fn list(&self, query: ListTodoQuery) -> AppResult<(Vec<Todo>, usize)> {
        let store = self
            .inner
            .read()
            .map_err(|e| AppError::Internal(e.to_string()))?;

        // 从共享存储克隆结果，返回的数据不借用锁内的实体。
        let mut todos: Vec<Todo> = store
            .values()
            .filter(|todo| {
                if let Some(completed) = query.completed {
                    todo.completed == completed
                } else {
                    true
                }
            })
            .cloned()
            .collect();

        // 时间相同时用 ID 打破平局，避免 HashMap 的无序遍历影响分页顺序。
        todos.sort_by_key(|todo| std::cmp::Reverse((todo.created_at, todo.id)));

        // 在分页前计数；即使 offset 超出范围，仍返回筛选后的总数。
        let total = todos.len();
        let offset = query.offset.unwrap_or(0);
        let limit = query.limit.unwrap_or(20);

        // 分页处理
        let items: Vec<Todo> = todos.into_iter().skip(offset).take(limit).collect();

        Ok((items, total))
    }

    /// 更新 Todo
    ///
    /// 仅更新请求中提供的字段，未提供的字段保持原值。
    pub fn update(&self, id: Uuid, req: UpdateTodoRequest) -> AppResult<Todo> {
        // transpose 将 Option<Result<_>> 转为 Result<Option<_>>；校验失败时
        // 在获取写锁和修改任何字段之前返回，避免产生部分更新。
        let title = req.title.map(validate_title).transpose()?;
        let mut store = self
            .inner
            .write()
            .map_err(|e| AppError::Internal(e.to_string()))?;

        let todo = store
            .get_mut(&id)
            .ok_or_else(|| AppError::NotFound(format!("Todo with id {} not found", id)))?;

        // 部分更新：仅更新有值的字段
        if let Some(title) = title {
            todo.title = title;
        }
        if let Some(description) = req.description {
            todo.description = Some(description);
        }
        if let Some(completed) = req.completed {
            todo.completed = completed;
        }
        todo.updated_at = Utc::now();

        Ok(todo.clone())
    }

    /// 删除 Todo
    pub fn delete(&self, id: Uuid) -> AppResult<()> {
        let mut store = self
            .inner
            .write()
            .map_err(|e| AppError::Internal(e.to_string()))?;

        store
            .remove(&id)
            .ok_or_else(|| AppError::NotFound(format!("Todo with id {} not found", id)))?;

        Ok(())
    }
}
