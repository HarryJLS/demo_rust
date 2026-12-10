# 项目架构与开发约定

本文件适用于整个仓库。项目用于演示 Rust Web 开发、异步任务、日志链路和 ORM 数据库访问，保持示例简单、可独立运行。

## 技术栈与入口

- Rust 2021、axum 0.7、Tokio 1：HTTP 服务和异步运行时。
- Serde / serde_json：请求解析、响应与示例结果的 JSON 序列化。
- tracing / tracing-subscriber：结构化日志、请求 span 与日志过滤。
- SeaORM 1.1 + SQLite：独立数据库示例。
- UUID / Chrono：待办 ID、traceId 及业务时间。

`cargo run` 启动 Web 服务；`cargo run --example seaorm_demo` 运行数据库示例。Web 待办当前使用内存存储，SeaORM 示例使用独立的 SQLite 内存数据库，两者尚未共用存储。

## 目录职责

```text
src/
  main.rs                 服务启动、配置读取、日志初始化、优雅退出
  lib.rs                  app() 路由组装、共享状态、公共工具导出
  common/
    mod.rs                公共工具入口、with_global_middleware 中间件组装
    logging.rs            统一日志工具
    request_trace.rs      traceId 中间件、上下文、异步任务传递
    request_trace/tests.rs 请求头、错误响应、上下文单元测试
    exception.rs          全局请求 panic 捕获与统一 500 响应
  handler/                HTTP 路由和请求处理器
  model/                  Todo 实体、创建/更新请求、查询参数
  store/                  TodoStore 内存存储和业务数据操作
  response.rs             ApiResponse、PageResponse
  error.rs                AppError、AppResult 和 HTTP 错误转换
  tests.rs                页面、健康检查和 Todo API 测试
static/index.html         中文待办页面、CSS 和原生 JavaScript
examples/seaorm_demo.rs   Tokio + Serde + SeaORM 数据库示例
tests/trace_logging.rs    并发请求、任务、下游服务的日志链路集成测试
tests/trace_http.rs       真实 TCP/HTTP 跨服务链路验证
tests/global_exception.rs panic 捕获、错误日志、traceId 和响应验证
README.md                运行、接口和工具使用说明
```

## Web 请求流程

```text
main.rs 启动 Tokio、初始化日志、绑定监听地址
  -> lib.rs::app() 构建 Router 和 TodoStore，common::with_global_middleware 挂载全局处理
  -> common::request_trace::middleware 校验/生成 traceId、创建请求 span
  -> common::exception::middleware 保护内层请求 future，捕获 panic
  -> handler 提取 State / Path / Query / Json
  -> store 校验标题、执行数据操作
  -> ApiResponse / AppError 转为 HTTP 响应
  -> middleware 写回 x-trace-id、记录状态码与耗时
```

- `/` 通过 `include_str!` 将页面编译进二进制，修改页面后需要重新编译启动。
- `/health` 返回健康状态；Todo 接口统一挂载在 `/api/v1/todos`。
- axum 0.7 的路径参数采用 `/:id`，保持路由写法与依赖版本一致。
- handler 负责 HTTP 参数提取和响应组装，存储操作及标题校验留在 `store`。
- `TodoStore` 使用 `Arc<RwLock<HashMap<Uuid, Todo>>>`，跨请求共享；锁作用域内不执行 `.await`。
- 列表先按完成状态筛选，再按创建时间及 ID 倒序排序，最后分页；`total` 为筛选后的总数。
- 更新仅修改提供的字段；空标题返回 400，资源不存在返回 404。内存数据在重启后清空。
- 成功响应包含 `code: 0`、`message`、`data`；分页数据包含 `items`、`total`、`limit`、`offset`。
- 业务错误通过 `AppError` 转换；框架参数解析错误沿用 axum 的默认响应。内部错误详情只写日志。
- 全局中间件统一使用 `with_global_middleware` 挂载，保证 traceId 在异常捕获前初始化、捕获后的 500 响应也经过链路日志与响应头处理。
- panic 记录 ERROR 日志和 `panic_message`，返回与业务内部错误共用的固定 500 JSON。不要将异常详情写入客户端响应，也不要添加用于触发 panic 的生产路由。
- 异常捕获保护响应生成前的请求 future；`panic=abort`、响应流中的异常及独立任务的 `JoinError` 不在捕获范围，调用方需要处理。捕获不会回滚已完成的写入。

## 日志与 traceId

- 日志、traceId 和异常处理统一放在 `common` 层，通过 `crate::common` 或 `demo_rust::common` 引用；公共层不依赖业务 handler、model、store 或 AppError。
- 在程序入口调用一次 `logging::init()`；业务代码通过 `logging::info!`、`debug!`、`warn!`、`error!` 等宏输出日志。
- 使用结构化字段记录业务 ID 和事件，避免打印整个请求体或敏感数据。
- `RUST_LOG` 控制过滤规则，默认 INFO；`LOG_FORMAT` 支持 `text`（默认）和 `json`。日志写入 stderr。
- 中间件接受单个 `x-trace-id`，允许 1–128 个 ASCII 字母、数字、`-`、`_`、`.`；缺失、非法或重复时生成 32 位无连字符 UUID v4。
- 本服务生成 traceId 统一使用 `common::request_trace::generate_trace_id()`，内部为 `Uuid::new_v4().simple().to_string()`；Web 请求与示例共用，输出 32 位小写十六进制字符串。
- 中间件将规范化后的 ID 写入请求头、`Extension<TraceContext>` 和响应头；成功、业务错误、参数错误、404 与 405 都需要覆盖。
- 请求 span 包含 `trace_id`、`method`、`path`；结束日志记录 `status`、`latency_ms`。4xx 使用 WARN，5xx 使用 ERROR，其余使用 INFO。
- 业务层通过 `request_trace::current()` 获取上下文，请求外返回 `None`。不要使用全局可变变量保存当前请求的 ID。
- 请求内新建任务使用 `request_trace::spawn`，继承任务局部上下文、当前 span 和 subscriber；处理返回的 `JoinHandle`。普通 `tokio::spawn` 不自动继承这些上下文。
- 调用下游 HTTP 服务时，使用 `TraceContext::inject_into` 写入请求头，再发送请求。
- 出站 HTTP 客户端不会自动携带任务上下文中的 ID；上下游统一使用 `x-trace-id`。当前不解析 `traceparent`、`b3` 或 `traceId` 头。
- 异步 span 使用 `.instrument(...)` / `.in_current_span()`；不要在跨 `.await` 的代码中持有 `span.enter()` guard。

## 数据库示例

`examples/seaorm_demo.rs` 在一个文件内展示 Entity、ActiveModel、JSON 请求类型和结果结构，便于阅读和运行。

流程为连接数据库、按 Entity 建表、Serde 解析输入、插入记录、Tokio 任务查询、筛选、更新、删除、Serde 输出结果。SQLite 内存数据库将连接池限制为一个连接，确保各次查询访问同一数据库。

示例通过根 span 和 `.in_current_span()` 关联任务日志；stdout 输出结果 JSON，stderr 输出日志。每次运行重新创建数据库，不写入持久化文件。若后续将 Web 存储改为数据库，应通过应用共享状态传递连接池，并同步更新架构说明和测试。

## 前端与维护约定

- 前端使用原生 HTML/CSS/JavaScript，不需要 Node.js 或打包工具。
- 用户内容通过 `textContent` 写入 DOM，保持表单校验、加载状态和错误提示。
- 保持 `main.rs` 的启动职责清晰，复用逻辑放入库模块；HTTP 接口变更同时更新 README。
- 修改依赖后同步提交 `Cargo.lock`，不提交 `target/`、数据库临时文件和日志。

## 验证

修改 Rust 代码后运行：

```bash
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --all-targets --locked
```

`--all-targets` 会覆盖数据库示例中的测试。日志与全局异常集成测试在各自独立的测试进程中初始化全局 subscriber，以验证实际日志的 traceId 关联，避免其他单元测试影响日志采集。

修改数据库示例后实际运行 `cargo run --example seaorm_demo --locked`；修改前端后验证页面交互。链路逻辑变更需验证合法 ID 的保留、非法 ID 的生成、错误响应回传及并发隔离；`trace_http` 测试使用 reqwest 测试依赖和临时本地端口验证真实网络调用。
