//! 运行：cargo run --example seaorm_demo
//! Tokio 异步任务 + Serde JSON + SeaORM SQLite CRUD + tracing 链路日志。

use demo_rust::common::{logging, request_trace::generate_trace_id};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectOptions, ConnectionTrait, Database, DbErr, EntityTrait,
    IntoActiveModel, QueryFilter, Schema, Set,
};
use serde::{Deserialize, Serialize};
use tracing::Instrument;

// 派生宏根据 Model 生成 Entity、Column 和 ActiveModel；本例没有关联表。
mod entity {
    use sea_orm::entity::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel, Serialize, Deserialize)]
    #[sea_orm(table_name = "notes")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub title: String,
        pub completed: bool,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Debug, Deserialize)]
struct CreateNote {
    title: String,
}

#[derive(Debug, Serialize)]
struct DemoResult {
    created: entity::Model,
    found: entity::Model,
    updated: entity::Model,
    pending: Vec<entity::Model>,
    deleted_rows: u64,
    remaining_count: usize,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    logging::init()?;
    let trace_id = generate_trace_id();
    let span = tracing::info_span!("seaorm_demo", %trace_id);
    let result = run_demo().instrument(span).await?;
    // Serde 将 ORM 查询结果序列化为 JSON。
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

async fn run_demo() -> Result<DemoResult, Box<dyn std::error::Error + Send + Sync>> {
    // 单连接保证 SQLite 内存数据库在所有查询中共享；无需安装数据库服务。
    let mut options = ConnectOptions::new("sqlite::memory:");
    options.max_connections(1).sqlx_logging(false);
    let db = Database::connect(options).await?;
    let backend = db.get_database_backend();
    // 直接根据 Entity 建表，便于示例独立运行；每次运行都会创建新数据库。
    let schema = Schema::new(backend);
    let table = schema.create_table_from_entity(entity::Entity);
    db.execute(backend.build(&table)).await?;
    logging::info!("SQLite notes table created");

    // Serde 将请求 JSON 反序列化为 Rust 结构体，再交给 SeaORM 插入。
    let request: CreateNote = serde_json::from_str(r#"{"title":"学习 SeaORM 异步查询"}"#)?;
    // Set 标记需要写入的字段，默认未设置的自增主键由数据库生成。
    let created = entity::ActiveModel {
        title: Set(request.title),
        completed: Set(false),
        ..Default::default()
    }
    .insert(&db)
    .await?;
    logging::info!(note_id = created.id, "note inserted");

    // 克隆连接池句柄交给 Tokio 任务，显式继承当前 tracing span。
    let query_db = db.clone();
    let id = created.id;
    let found = tokio::spawn(
        async move {
            let note = entity::Entity::find_by_id(id)
                .one(&query_db)
                .await?
                .ok_or_else(|| DbErr::RecordNotFound(format!("note {id}")))?;
            logging::info!(note_id = note.id, "note queried in Tokio task");
            Ok::<_, DbErr>(note)
        }
        .in_current_span(),
    )
    // 第一个 ? 处理任务 JoinError，第二个 ? 处理任务内部的数据库错误。
    .await??;

    let pending = entity::Entity::find()
        .filter(entity::Column::Completed.eq(false))
        .all(&db)
        .await?;
    logging::info!(count = pending.len(), "pending notes queried");

    // 已查询的字段转为 Unchanged，仅将 completed 标为 Set 后参与更新。
    let mut active = found.clone().into_active_model();
    active.completed = Set(true);
    let updated = active.update(&db).await?;
    logging::info!(note_id = updated.id, "note updated");

    let deleted_rows = entity::Entity::delete_by_id(id)
        .exec(&db)
        .await?
        .rows_affected;
    let remaining_count = entity::Entity::find().all(&db).await?.len();
    logging::info!(deleted_rows, remaining_count, "note deleted");
    db.close().await?;

    Ok(DemoResult {
        created,
        found,
        updated,
        pending,
        deleted_rows,
        remaining_count,
    })
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn sqlite_demo_round_trips_json_and_completes_crud() {
        let result = super::run_demo().await.unwrap();
        assert_eq!(result.created, result.found);
        assert!(!result.created.completed);
        assert_eq!(result.pending, vec![result.created.clone()]);
        assert_eq!(result.updated.id, result.created.id);
        assert!(result.updated.completed);
        assert_eq!(result.deleted_rows, 1);
        assert_eq!(result.remaining_count, 0);
        let json = serde_json::to_string(&result.found).unwrap();
        let decoded: super::entity::Model = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, result.found);
    }
}
