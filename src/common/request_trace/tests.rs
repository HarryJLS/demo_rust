use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Request, StatusCode},
    middleware,
    routing::get,
    Router,
};
use tower::ServiceExt;
use uuid::Uuid;

use super::{current, spawn, TRACE_ID_HEADER};

async fn health_with_headers(headers: HeaderMap) -> axum::response::Response {
    let mut request = Request::builder()
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    *request.headers_mut() = headers;
    crate::app().oneshot(request).await.unwrap()
}

#[tokio::test]
async fn preserves_valid_upstream_trace_id() {
    let mut headers = HeaderMap::new();
    // 支持常见业务 ID 以及边界长度，不要求上游使用 UUID。
    for id in ["upstream-order_123.abc".to_string(), "a".repeat(128)] {
        headers.insert(TRACE_ID_HEADER, HeaderValue::from_str(&id).unwrap());
        let response = health_with_headers(headers.clone()).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[TRACE_ID_HEADER], id);
    }
    assert!(current().is_none());
}

#[tokio::test]
async fn generates_unique_ids_for_missing_invalid_and_duplicate_headers() {
    let mut inputs = vec![HeaderMap::new()];
    for value in [
        HeaderValue::from_static(""),
        HeaderValue::from_static("has space"),
        HeaderValue::from_static("comma,separated"),
        HeaderValue::from_bytes(&[0xff]).unwrap(),
        HeaderValue::from_str(&"a".repeat(129)).unwrap(),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(TRACE_ID_HEADER, value);
        inputs.push(headers);
    }
    let mut duplicates = HeaderMap::new();
    duplicates.append(TRACE_ID_HEADER, HeaderValue::from_static("first"));
    duplicates.append(TRACE_ID_HEADER, HeaderValue::from_static("second"));
    inputs.push(duplicates);

    let mut seen = std::collections::HashSet::new();
    for headers in inputs {
        let response = health_with_headers(headers).await;
        let id = response.headers()[TRACE_ID_HEADER].to_str().unwrap();
        assert_eq!(id.len(), 32);
        assert!(id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')));
        assert_eq!(Uuid::parse_str(id).unwrap().get_version_num(), 4);
        assert!(seen.insert(id.to_string()));
    }
}

#[tokio::test]
async fn includes_trace_id_on_business_and_framework_errors() {
    for (method, path, body, expected_status) in [
        (
            "POST",
            "/api/v1/todos",
            r#"{"title":" "}"#,
            StatusCode::BAD_REQUEST,
        ),
        ("POST", "/api/v1/todos", "{", StatusCode::BAD_REQUEST),
        (
            "GET",
            "/api/v1/todos/not-a-uuid",
            "",
            StatusCode::BAD_REQUEST,
        ),
        (
            "GET",
            "/api/v1/todos?limit=invalid",
            "",
            StatusCode::BAD_REQUEST,
        ),
        ("GET", "/not-found", "", StatusCode::NOT_FOUND),
        ("POST", "/health", "", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let response = crate::app()
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .header(TRACE_ID_HEADER, "error-case-id")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), expected_status, "{method} {path}");
        assert_eq!(response.headers()[TRACE_ID_HEADER], "error-case-id");
    }
    let response = Router::new()
        .route(
            "/error",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .layer(middleware::from_fn(super::middleware))
        .oneshot(
            Request::builder()
                .uri("/error")
                .header(TRACE_ID_HEADER, "internal-error-id")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()[TRACE_ID_HEADER], "internal-error-id");
}

#[tokio::test]
async fn spawned_task_outside_request_has_no_trace_context() {
    assert!(current().is_none());
    assert!(spawn(async { current() }).await.unwrap().is_none());
}
