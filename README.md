# axum 每日待办

一个简单的 Rust Web 项目，使用 axum 0.7、Tokio 和 Serde。首页提供中文待办管理界面，后端提供 JSON API，无需安装 Node.js 或配置数据库。

## 启动

安装 Rust 工具链后，在项目目录运行：

```bash
cargo run
```

浏览器打开 <http://127.0.0.1:8080>，可以新增、编辑、完成、删除待办，并按完成状态筛选、分页查看。按 `Ctrl+C` 关闭服务。

通过环境变量修改监听地址和日志级别：

```bash
APP_ADDR=0.0.0.0:3000 RUST_LOG=demo_rust=info cargo run
```

数据使用线程安全的内存存储，重启后会清空。

## 公共工具层

日志、traceId 和全局异常处理统一放在 `src/common/`，业务代码通过 `demo_rust::common` 引用。`common::with_global_middleware` 集中管理中间件顺序；公共层不依赖业务模型、处理器或存储。

## 统一日志与 traceId

`src/common/logging.rs` 封装日志初始化，并统一导出 `debug!`、`info!`、`warn!`、`error!`、`trace!`。启动时调用一次 `logging::init()`，业务层使用结构化字段输出日志：

```rust
use demo_rust::common::logging;

logging::info!(todo_id = %todo.id, "todo created");
```

默认向标准错误输出文本日志、级别为 INFO。可使用 `RUST_LOG` 调整级别，设置 `LOG_FORMAT=json` 输出 JSON 日志：

```bash
LOG_FORMAT=json RUST_LOG=info cargo run
```

每个 HTTP 请求的日志 span 包含 `trace_id`、`method`、`path`；请求结束日志包含 `status` 和 `latency_ms`。请求处理中的业务日志自动关联同一 span。4xx 请求记录 WARN，5xx 请求记录 ERROR，其余记录 INFO。

`src/common/request_trace.rs` 的中间件统一管理 `x-trace-id`：

- 接收上游传入的 ID；缺失、不合法或重复时生成新的 UUID v4（32 位无连字符）。
- 上游 ID 支持 1–128 个 ASCII 字母、数字、`-`、`_`、`.`。
- 将 ID 写入请求头和请求扩展，并通过响应头返回，包括 404 和参数解析错误响应。
- 在请求内通过 `request_trace::current()` 获取上下文，或在 handler 中提取 `Extension<TraceContext>`。

本服务生成 traceId 时统一调用 `common::request_trace::generate_trace_id()`，内部使用 `Uuid::new_v4().simple().to_string()`，得到 32 位小写十六进制字符串（UUID 去掉横杠）。Web 请求和数据库示例共用该方法。

```bash
curl -i http://127.0.0.1:8080/health -H 'x-trace-id: order-123'
```

响应头会包含 `x-trace-id: order-123`，对应日志中的 `trace_id` 也是 `order-123`。不传请求头时，查看响应头即可获得本次请求的 ID。

调用下游服务时，将当前上下文注入 HTTP 客户端的请求头，再发送请求：

```rust
use demo_rust::common::request_trace;

if let Some(context) = request_trace::current() {
    context.inject_into(outgoing_request.headers_mut());
}
```

在请求内启动异步任务，使用封装的 `spawn` 传递 traceId 和日志 span，并等待任务完成：

```rust
use demo_rust::common::{logging, request_trace};

let task = request_trace::spawn(async {
    logging::info!("running background work");
    request_trace::current().map(|context| context.as_str().to_string())
});
let trace_id = task.await?;
```

普通 `tokio::spawn` 不会自动继承请求上下文。请求外的 `current()` 返回 `None`，可避免并发请求之间混用 ID。

### 跨服务传递条件

其他服务调用本服务时，只要发送合法的 `x-trace-id`，本服务就会自动沿用它；未提供、非法或重复的 ID 会被替换为新生成的 ID。HTTP 请求头名称不区分大小写。

本服务调用其他服务时，必须将当前上下文通过 `inject_into` 写入出站请求头；普通 HTTP 客户端不会自动继承日志 span 或任务上下文中的 ID。下游也需要识别并沿用同一个 `x-trace-id`。

如果使用 reqwest，可先构建请求再注入：

```rust
use demo_rust::common::request_trace;

let mut outgoing_request = client.get(url).build()?;
if let Some(context) = request_trace::current() {
    context.inject_into(outgoing_request.headers_mut());
}
let response = client.execute(outgoing_request).await?;
```

reqwest 当前作为测试依赖使用，业务代码采用该客户端时需添加对应运行时依赖。当前协议只解析 `x-trace-id`，不会从 `traceparent`、`b3` 或名为 `traceId` 的头自动提取 ID；网关或其他服务使用这些协议时，需要先约定或适配头格式。

`tests/trace_http.rs` 使用两个真实本地 HTTP 服务，覆盖入站 ID 的保留和生成、异步任务中的出站注入、未注入时的链路断开，以及并发调用的 ID 隔离：

```bash
cargo test --test trace_http --locked
```

## 全局异常捕获

`src/common/exception.rs` 捕获 HTTP 请求处理期间的 panic，包括 handler、参数提取和内层中间件，以及 `.await` 之后发生的 panic。应用通过 `with_global_middleware` 统一挂载，执行顺序为链路中间件 → 异常捕获 → 路由处理。

捕获后返回 HTTP 500，并复用业务内部错误的 JSON 格式：

```json
{"code":"INTERNAL_ERROR","message":"Internal server error"}
```

响应头保留 `x-trace-id`。异常详情通过 ERROR 日志中的 `panic_message` 记录，关联当前请求 span，响应不暴露异常内容。业务 `AppError` 及 axum 参数解析错误仍按原有方式处理。

需要给其他路由应用同样的全局处理时：

```rust
use axum::{routing::get, Router};
use demo_rust::common::with_global_middleware;

let app = with_global_middleware(
    Router::new().route("/health", get(|| async { "ok" })),
);
```

捕获范围是响应生成前的请求 future；不能捕获 `panic=abort`、已开始发送的流式响应中的 panic，也不能代替独立 Tokio 任务的 `JoinError` 处理。调用方应检查 `JoinHandle` 的结果；捕获 panic 不会回滚已经完成的数据操作。

验证同步、异步、字符串及非字符串 panic、traceId 关联和异常后的正常请求：

```bash
cargo test --test global_exception --locked
```

## Tokio + Serde + SeaORM 数据库示例

运行独立示例：

```bash
cargo run --example seaorm_demo
```

示例代码位于 `examples/seaorm_demo.rs`，使用 SeaORM 1.1 和 SQLite 内存数据库，不需要安装数据库服务。流程如下：

1. `#[tokio::main]` 启动异步运行时，连接数据库并按 Entity 创建 `notes` 表。
2. Serde 将 JSON 请求反序列化为结构体，SeaORM 插入记录。
3. 克隆数据库连接池句柄，使用 `tokio::spawn` 查询记录，并通过 `.in_current_span()` 继承日志链路。
4. 查询未完成记录、更新完成状态、删除记录。
5. Serde 将查询结果和操作汇总序列化为 JSON 输出。

所有示例日志关联同一个 `seaorm_demo` span 和 `trace_id`；JSON 输出中的 `updated.completed` 为 `true`、`deleted_rows` 为 `1`、`remaining_count` 为 `0`。示例每次运行创建独立的内存数据库，Web 待办接口仍使用原来的内存存储。

```bash
LOG_FORMAT=json RUST_LOG=info cargo run --example seaorm_demo
```

## 接口

| 方法 | 路径 | 功能 |
| --- | --- | --- |
| GET | `/` | 待办页面 |
| GET | `/health` | 健康检查，返回 `{"status":"ok"}` |
| POST | `/api/v1/todos` | 创建待办 |
| GET | `/api/v1/todos` | 查询列表 |
| GET | `/api/v1/todos/:id` | 查询单条待办 |
| PUT | `/api/v1/todos/:id` | 更新提供的字段 |
| DELETE | `/api/v1/todos/:id` | 删除待办 |

创建示例：

```bash
curl -X POST http://127.0.0.1:8080/api/v1/todos \
  -H 'Content-Type: application/json' \
  -d '{"title":"学习 axum","description":"编写第一个路由"}'
```

查询示例（`completed` 可选，`limit` 默认 20，`offset` 默认 0）：

```bash
curl 'http://127.0.0.1:8080/api/v1/todos?completed=false&limit=10&offset=0'
```

更新示例（将 `<id>` 替换为创建接口返回的 UUID）：

```bash
curl -X PUT 'http://127.0.0.1:8080/api/v1/todos/<id>' \
  -H 'Content-Type: application/json' \
  -d '{"completed":true}'
```

创建和更新时，标题会去掉首尾空白，空标题返回 HTTP 400。更新时省略的字段保留原值；清空备注可传入 `"description":""`。资源不存在时返回 HTTP 404。

成功响应格式为 `{"code":0,"message":"success","data":...}`。列表的 `data` 包含 `items`、`total`、`limit`、`offset`。业务错误返回 `{"code":"BAD_REQUEST","message":"..."}` 等结构；UUID、JSON 和查询参数解析错误使用 axum 默认响应。

## 项目结构

```text
src/
  main.rs          # 启动服务
  lib.rs           # 页面路由和共享状态
  common/          # 公共工具和统一中间件入口
    mod.rs         # with_global_middleware 统一组装中间件
    logging.rs     # 日志工具
    request_trace.rs # traceId 上下文与任务传递
    exception.rs   # 全局请求 panic 捕获
  handler/         # Todo HTTP 接口
  model/           # 数据模型和请求参数
  store/           # 内存存储
  error.rs         # 错误处理
  response.rs      # 响应结构
static/index.html  # 页面、样式和交互脚本
examples/seaorm_demo.rs # Tokio + Serde + SeaORM SQLite 示例
tests/trace_logging.rs # 并发链路与实际日志采集验证
tests/trace_http.rs # 真实 TCP/HTTP 跨服务验证
tests/global_exception.rs # panic 捕获、traceId 和响应验证
```

## 检查

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```
