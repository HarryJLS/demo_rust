use axum::{
    body::{to_bytes, Body},
    extract::{Extension, State},
    http::{HeaderMap, HeaderValue, Request},
    middleware,
    routing::get,
    Json, Router,
};
use demo_rust::common::{
    logging,
    request_trace::{self, current, spawn, TraceContext, TRACE_ID_HEADER},
};
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};
use tokio::{sync::Barrier, task::JoinSet};
use tower::ServiceExt;

async fn health_with_headers(headers: HeaderMap) -> axum::response::Response {
    let mut request = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    *request.headers_mut() = headers;
    demo_rust::app().oneshot(request).await.unwrap()
}

async fn trace_probe(
    State(barrier): State<Arc<Barrier>>,
    Extension(context): Extension<TraceContext>,
    headers: HeaderMap,
) -> Json<Value> {
    barrier.wait().await;
    tokio::task::yield_now().await;
    let current_id = current().unwrap().as_str().to_string();
    logging::info!(expected_trace_id = %current_id, "probe handler");
    let child_id = spawn(async {
        tokio::task::yield_now().await;
        let id = current().unwrap().as_str().to_string();
        logging::info!(expected_trace_id = %id, "probe child task");
        id
    })
    .await
    .unwrap();

    let mut downstream = HeaderMap::new();
    downstream.insert(TRACE_ID_HEADER, HeaderValue::from_static("old-id"));
    context.inject_into(&mut downstream);
    // 再进入一个服务的中间件，验证向下游注入的 ID 真正被接收并回传。
    let downstream_response = health_with_headers(downstream).await;
    Json(json!({
        "extension": context.as_str(),
        "current": current_id,
        "child": child_id,
        "request_header": headers[TRACE_ID_HEADER].to_str().unwrap(),
        "downstream": downstream_response.headers()[TRACE_ID_HEADER].to_str().unwrap(),
    }))
}

struct LogWriter {
    output: Arc<Mutex<Vec<u8>>>,
    buffer: Vec<u8>,
}

impl Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buffer.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.output.lock().unwrap().extend_from_slice(&self.buffer);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_requests_keep_context_and_logs_isolated_across_tasks_and_services() {
    const REQUESTS: usize = 16;
    let captured = Arc::new(Mutex::new(Vec::new()));
    let output = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_writer(move || LogWriter {
            output: output.clone(),
            buffer: Vec::new(),
        })
        .finish();
    // 与服务启动方式一致：本测试独占一个进程，使用全局 subscriber。
    tracing::subscriber::set_global_default(subscriber).unwrap();
    let app = Router::new()
        .route("/probe", get(trace_probe))
        .with_state(Arc::new(Barrier::new(REQUESTS)))
        .layer(middleware::from_fn(request_trace::middleware));
    let mut requests = JoinSet::new();
    for index in 0..REQUESTS {
        let app = app.clone();
        requests.spawn(async move {
            let id = format!("concurrent-{index}");
            let response = app
                .oneshot(
                    Request::builder()
                        .uri("/probe")
                        .header(TRACE_ID_HEADER, &id)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.headers()[TRACE_ID_HEADER], id);
            let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            for field in [
                "extension",
                "current",
                "child",
                "request_header",
                "downstream",
            ] {
                assert_eq!(body[field], id, "{field}");
            }
            assert!(current().is_none());
        });
    }
    // 使用超时让上下文或调度错误直接表现为测试失败，避免 barrier 永久等待。
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while let Some(result) = requests.join_next().await {
            result.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(current().is_none());

    let logs = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
    let mut handler_events = 0;
    let mut child_events = 0;
    let mut completion_events = 0;
    for line in logs.lines() {
        let event: Value = serde_json::from_str(line).unwrap();
        match event["fields"]["message"].as_str().unwrap() {
            "probe handler" => handler_events += 1,
            "probe child task" => child_events += 1,
            "request finished" => {
                completion_events += 1;
                assert_eq!(event["fields"]["status"], 200);
                assert!(event["fields"]["latency_ms"].as_f64().unwrap() >= 0.0);
            }
            _ => continue,
        }
        assert!(event["span"]["trace_id"]
            .as_str()
            .unwrap()
            .starts_with("concurrent-"));
        if let Some(expected) = event["fields"]["expected_trace_id"].as_str() {
            assert_eq!(event["span"]["trace_id"], expected);
        }
    }
    assert_eq!(handler_events, REQUESTS);
    assert_eq!(child_events, REQUESTS);
    assert_eq!(completion_events, REQUESTS * 2, "captured logs: {logs}");
}
