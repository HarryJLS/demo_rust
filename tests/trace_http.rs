//! 使用真实 TCP/HTTP 验证上游 -> 本服务 -> 下游的链路传递。
use std::time::Duration;

use axum::{
    extract::{Extension, State},
    http::{HeaderMap, StatusCode},
    routing::get,
    Json, Router,
};
use demo_rust::common::{
    request_trace::{self, TraceContext, TRACE_ID_HEADER},
    with_global_middleware,
};
use reqwest::Client;
use serde_json::{json, Value};
use tokio::{net::TcpListener, task::JoinHandle};

struct TestServer {
    url: String,
    task: JoinHandle<()>,
}

impl TestServer {
    async fn start(app: Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Self { url, task }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone)]
struct ForwardState {
    client: Client,
    downstream_url: String,
}

async fn echo(Extension(context): Extension<TraceContext>, headers: HeaderMap) -> Json<Value> {
    tokio::task::yield_now().await;
    Json(json!({
        "received_header": headers[TRACE_ID_HEADER].to_str().unwrap(),
        "context_id": context.as_str(),
        "current_id": request_trace::current().unwrap().as_str(),
    }))
}

async fn forward(
    State(state): State<ForwardState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    forward_request(state, headers, true).await
}

async fn without_injection(
    State(state): State<ForwardState>,
    headers: HeaderMap,
) -> Result<Json<Value>, StatusCode> {
    forward_request(state, headers, false).await
}

async fn forward_request(
    state: ForwardState,
    headers: HeaderMap,
    inject: bool,
) -> Result<Json<Value>, StatusCode> {
    let incoming_id = headers[TRACE_ID_HEADER].to_str().unwrap().to_string();
    // 同时验证公共工具的任务上下文在出站请求执行时仍然存在。
    let result = request_trace::spawn(async move {
        let context = request_trace::current().ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut request = state
            .client
            .get(format!("{}/echo", state.downstream_url))
            .build()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if inject {
            context.inject_into(request.headers_mut());
        }
        let response = state
            .client
            .execute(request)
            .await
            .map_err(|_| StatusCode::BAD_GATEWAY)?;
        let response_id = response.headers()[TRACE_ID_HEADER]
            .to_str()
            .unwrap()
            .to_string();
        let body: Value = response.json().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
        Ok::<_, StatusCode>(json!({
            "incoming_id": incoming_id,
            "task_id": context.as_str(),
            "downstream_response_id": response_id,
            "downstream": body,
        }))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(Json(result))
}

fn assert_same_trace(body: &Value, id: &str) {
    assert_eq!(body["incoming_id"], id);
    assert_eq!(body["task_id"], id);
    assert_eq!(body["downstream_response_id"], id);
    for field in ["received_header", "context_id", "current_id"] {
        assert_eq!(body["downstream"][field], id, "{field}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn real_http_propagates_trace_ids_in_both_directions_and_requires_outbound_injection() {
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .no_proxy()
        .build()
        .unwrap();
    let downstream = TestServer::start(with_global_middleware(
        Router::new().route("/echo", get(echo)),
    ))
    .await;
    let upstream = TestServer::start(with_global_middleware(
        Router::new()
            .route("/forward", get(forward))
            .route("/without-injection", get(without_injection))
            .with_state(ForwardState {
                client: client.clone(),
                downstream_url: downstream.url.clone(),
            }),
    ))
    .await;

    // 外部调用方带 ID、缺少 ID、非法 ID、重复 ID 的真实 HTTP 请求。
    for supplied in [
        vec!["upstream-order_123.abc"],
        vec![],
        vec!["has space"],
        vec!["first", "second"],
    ] {
        let mut request = client.get(format!("{}/forward", upstream.url));
        for id in &supplied {
            request = request.header("X-Trace-Id", *id);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let id = response.headers()[TRACE_ID_HEADER]
            .to_str()
            .unwrap()
            .to_string();
        if supplied.len() == 1 && supplied[0] == "upstream-order_123.abc" {
            assert_eq!(id, supplied[0]);
        } else {
            assert_eq!(id.len(), 32);
            assert_eq!(uuid::Uuid::parse_str(&id).unwrap().get_version_num(), 4);
        }
        assert_same_trace(&response.json::<Value>().await.unwrap(), &id);
    }

    // 当前协议只使用 x-trace-id，不会从其他 tracing 协议自动解析 ID。
    let response = client
        .get(format!("{}/forward", upstream.url))
        .header(
            "traceparent",
            "00-11111111111111111111111111111111-2222222222222222-01",
        )
        .send()
        .await
        .unwrap();
    let id = response.headers()[TRACE_ID_HEADER]
        .to_str()
        .unwrap()
        .to_string();
    assert_ne!(id, "11111111111111111111111111111111");
    assert_same_trace(&response.json::<Value>().await.unwrap(), &id);

    // 请求上下文存在，也不会让普通 HTTP 客户端自动添加 traceId。
    let response = client
        .get(format!("{}/without-injection", upstream.url))
        .header(TRACE_ID_HEADER, "injection-is-required")
        .send()
        .await
        .unwrap();
    assert_eq!(response.headers()[TRACE_ID_HEADER], "injection-is-required");
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["incoming_id"], "injection-is-required");
    assert_eq!(body["task_id"], "injection-is-required");
    assert_ne!(body["downstream_response_id"], "injection-is-required");
    assert_eq!(
        body["downstream"]["received_header"],
        body["downstream_response_id"]
    );

    // 多个真实请求同时经过本服务、异步任务和下游服务，ID 不串用。
    let mut requests = tokio::task::JoinSet::new();
    for index in 0..16 {
        let client = client.clone();
        let url = format!("{}/forward", upstream.url);
        requests.spawn(async move {
            let id = format!("http-concurrent-{index}");
            let response = client
                .get(url)
                .header(TRACE_ID_HEADER, &id)
                .send()
                .await
                .unwrap();
            assert_eq!(response.headers()[TRACE_ID_HEADER], id);
            assert_same_trace(&response.json::<Value>().await.unwrap(), &id);
        });
    }
    while let Some(result) = requests.join_next().await {
        result.unwrap();
    }
    assert!(request_trace::current().is_none());
}
