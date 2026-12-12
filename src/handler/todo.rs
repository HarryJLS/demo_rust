//! Todo 接口处理器
//!
//! 提供 Todo 的 CRUD RESTful API：
//! - POST   /todos     创建
//! - GET    /todos     列表查询
//! - GET    /todos/:id 详情
//! - PUT    /todos/:id 更新
//! - DELETE /todos/:id 删除

use axum::{
    extract::{Path, Query, State},
    routing::{delete, get, post, put},
    Json, Router,
};
use uuid::Uuid;

use crate::common::logging;
use crate::error::AppResult;
use crate::model::{CreateTodoRequest, ListTodoQuery, Todo, UpdateTodoRequest};
use crate::response::{ApiResponse, PageResponse};
use crate::store::TodoStore;

/// 构建 Todo 相关路由
/// Path、Query、Json 提取失败时由 axum 直接返回默认错误响应；
/// 提取成功后的业务校验和数据操作交给 TodoStore。
pub fn todo_routes() -> Router<TodoStore> {
    Router::new()
        .route("/todos", post(create_todo))
        .route("/todos", get(list_todos))
        .route("/todos/:id", get(get_todo))
        .route("/todos/:id", put(update_todo))
        .route("/todos/:id", delete(delete_todo))
}

/// 创建 Todo
async fn create_todo(
    State(store): State<TodoStore>,
    Json(req): Json<CreateTodoRequest>,
) -> AppResult<ApiResponse<Todo>> {
    let todo = store.create(req)?;
    logging::info!(todo_id = %todo.id, "todo created");
    Ok(ApiResponse::success(todo))
}

/// 查询 Todo 列表
///
/// 支持查询参数：
/// - completed: 按完成状态过滤
/// - limit: 每页数量
/// - offset: 偏移量
async fn list_todos(
    State(store): State<TodoStore>,
    Query(query): Query<ListTodoQuery>,
) -> AppResult<ApiResponse<PageResponse<Todo>>> {
    logging::debug!(?query, "listing todos");
    let limit = query.limit.unwrap_or(20);
    let offset = query.offset.unwrap_or(0);
    let (items, total) = store.list(query)?;
    let page = PageResponse::new(items, total, limit, offset);
    Ok(ApiResponse::success(page))
}

/// 获取单个 Todo
async fn get_todo(
    State(store): State<TodoStore>,
    Path(id): Path<Uuid>,
) -> AppResult<ApiResponse<Todo>> {
    logging::debug!(todo_id = %id, "getting todo");
    let todo = store.get(id)?;
    Ok(ApiResponse::success(todo))
}

/// 更新 Todo
async fn update_todo(
    State(store): State<TodoStore>,
    Path(id): Path<Uuid>,
    Json(req): Json<UpdateTodoRequest>,
) -> AppResult<ApiResponse<Todo>> {
    let todo = store.update(id, req)?;
    logging::info!(todo_id = %id, "todo updated");
    Ok(ApiResponse::success(todo))
}

/// 删除 Todo
async fn delete_todo(
    State(store): State<TodoStore>,
    Path(id): Path<Uuid>,
) -> AppResult<ApiResponse<()>> {
    store.delete(id)?;
    logging::info!(todo_id = %id, "todo deleted");
    Ok(ApiResponse::success(()))
}
