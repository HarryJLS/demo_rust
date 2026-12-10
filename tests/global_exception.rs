use std::{
    io::{self, Write},
    sync::{Arc, Mutex},
};

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    routing::get,
    Router,
};
use demo_rust::common::{request_trace, with_global_middleware};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn immediate_panic() -> StatusCode {
    panic!("private immediate panic detail");
}

async fn panic_after_await() -> StatusCode {
    tokio::task::yield_now().await;
    panic!("private asynchronous panic detail");
}

async fn non_string_panic() -> StatusCode {
    std::panic::panic_any(42_u32);
}

async fn owned_string_panic() -> StatusCode {
    std::panic::panic_any(String::from("private owned string detail"));
}

// 独立 Tokio 任务的异常由调用方处理；本例在 handler 重新展开以验证兜底边界。
async fn joined_task_panic() -> StatusCode {
    request_trace::spawn(async { panic!("private task panic detail") })
        .await
        .expect("joined task panicked");
    StatusCode::OK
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
async fn catches_panics_preserves_trace_and_keeps_serving_requests() {
    let captured = Arc::new(Mutex::new(Vec::new()));
    let output = captured.clone();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .json()
            .with_writer(move || LogWriter {
                output: output.clone(),
                buffer: Vec::new(),
            })
            .finish(),
    )
    .unwrap();

    let app = with_global_middleware(
        Router::new()
            .route("/immediate", get(immediate_panic))
            .route("/async", get(panic_after_await))
            .route("/non-string", get(non_string_panic))
            .route("/owned-string", get(owned_string_panic))
            .route("/task", get(joined_task_panic))
            .route("/health", get(|| async { "ok" })),
    );

    let paths = [
        "/immediate",
        "/async",
        "/non-string",
        "/owned-string",
        "/task",
    ];
    let mut requests = tokio::task::JoinSet::new();
    for (index, path) in paths.into_iter().enumerate() {
        let app = app.clone();
        requests.spawn(async move {
            let id = format!("panic-request-{index}");
            let response = app
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .header(request_trace::TRACE_ID_HEADER, &id)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(response.headers()[request_trace::TRACE_ID_HEADER], id);
            assert_eq!(response.headers()["content-type"], "application/json");
            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(
                body,
                json!({"code": "INTERNAL_ERROR", "message": "Internal server error"})
            );
            assert!(request_trace::current().is_none());
        });
    }
    while let Some(result) = requests.join_next().await {
        result.unwrap();
    }

    // 未携带上游 ID 的 panic 响应同样需要回传新生成的 traceId。
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/async")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let generated = response.headers()[request_trace::TRACE_ID_HEADER]
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(generated.len(), 32);
    assert!(request_trace::current().is_none());

    // 同一个应用在异常请求后继续处理正常请求和路由不存在的情况。
    for (path, status) in [
        ("/health", StatusCode::OK),
        ("/missing", StatusCode::NOT_FOUND),
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert!(response
            .headers()
            .contains_key(request_trace::TRACE_ID_HEADER));
    }

    let logs = String::from_utf8(captured.lock().unwrap().clone()).unwrap();
    let events: Vec<Value> = logs
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let panics: Vec<_> = events
        .iter()
        .filter(|event| event["fields"]["message"] == "request panicked")
        .collect();
    assert_eq!(panics.len(), 6);
    for event in &panics {
        assert_eq!(event["level"], "ERROR");
        let id = event["span"]["trace_id"].as_str().unwrap();
        let path = event["span"]["path"].as_str().unwrap();
        if id != generated {
            assert_eq!(
                path,
                paths[id
                    .strip_prefix("panic-request-")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()]
            );
        }
    }
    assert!(panics
        .iter()
        .any(|event| event["fields"]["panic_message"] == "private immediate panic detail"));
    assert!(panics
        .iter()
        .any(|event| event["fields"]["panic_message"] == "private asynchronous panic detail"));
    assert!(panics
        .iter()
        .any(|event| event["fields"]["panic_message"] == "private owned string detail"));
    assert!(panics
        .iter()
        .any(|event| event["fields"]["panic_message"] == "non-string panic payload"));
    assert_eq!(
        events
            .iter()
            .filter(|event| event["fields"]["message"] == "request finished"
                && event["fields"]["status"] == 500)
            .count(),
        6
    );
}
