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
    /// 支持按完成状态过滤，返回按创建时间倒序排列的结果。
    pub fn list(&self, query: ListTodoQuery) -> AppResult<(Vec<Todo>, usize)> {
        let store = self
            .inner
            .read()
            .map_err(|e| AppError::Internal(e.to_string()))?;

        // 根据查询条件过滤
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

        // 按创建时间倒序排列
        todos.sort_by_key(|todo| std::cmp::Reverse((todo.created_at, todo.id)));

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
