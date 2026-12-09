use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn request(app: &Router, method: &str, path: &str, body: Value) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn serves_homepage_and_health() {
    let app = super::app();
    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    assert!(std::str::from_utf8(&bytes).unwrap().contains("每日待办"));
    let (status, body) = request(&app, "GET", "/health", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"status": "ok"}));
}

#[tokio::test]
async fn todo_lifecycle_uses_shared_state() {
    let app = super::app();
    let (status, created) = request(
        &app,
        "POST",
        "/api/v1/todos",
        json!({"title": "  学习 axum  ", "description": "编写路由"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(created["data"]["title"], "学习 axum");
    assert_eq!(created["data"]["completed"], false);
    let path = format!("/api/v1/todos/{}", created["data"]["id"].as_str().unwrap());

    let (status, fetched) = request(&app, "GET", &path, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["data"], created["data"]);

    let (status, updated) = request(
        &app,
        "PUT",
        &path,
        json!({"completed": true, "description": ""}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["data"]["completed"], true);
    assert_eq!(updated["data"]["description"], "");
    assert_eq!(updated["data"]["title"], "学习 axum");

    let (status, deleted) = request(&app, "DELETE", &path, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(deleted["code"], 0);
    let (status, missing) = request(&app, "GET", &path, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["code"], "NOT_FOUND");
}

#[tokio::test]
async fn invalid_title_does_not_create_or_partially_update_todo() {
    let app = super::app();
    let (status, body) = request(&app, "POST", "/api/v1/todos", json!({"title": " \t\n "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "BAD_REQUEST");
    let (_, list) = request(&app, "GET", "/api/v1/todos", Value::Null).await;
    assert_eq!(list["data"]["total"], 0);

    let (_, created) = request(&app, "POST", "/api/v1/todos", json!({"title": "保留原值"})).await;
    let path = format!("/api/v1/todos/{}", created["data"]["id"].as_str().unwrap());
    let (status, _) = request(
        &app,
        "PUT",
        &path,
        json!({"title": "   ", "completed": true}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, fetched) = request(&app, "GET", &path, Value::Null).await;
    assert_eq!(fetched["data"], created["data"]);
}

#[tokio::test]
async fn list_filters_before_paginating_and_reports_total() {
    let app = super::app();
    for index in 0..3 {
        let (_, created) = request(
            &app,
            "POST",
            "/api/v1/todos",
            json!({"title": format!("任务 {index}")}),
        )
        .await;
        if index == 1 {
            let path = format!("/api/v1/todos/{}", created["data"]["id"].as_str().unwrap());
            request(&app, "PUT", &path, json!({"completed": true})).await;
        }
    }
    let (status, body) = request(
        &app,
        "GET",
        "/api/v1/todos?completed=false&limit=1&offset=1",
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["data"]["total"], 2);
    assert_eq!(body["data"]["limit"], 1);
    assert_eq!(body["data"]["offset"], 1);
    assert_eq!(body["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["data"]["items"][0]["title"], "任务 0");

    let (_, empty) = request(&app, "GET", "/api/v1/todos?limit=10&offset=99", Value::Null).await;
    assert_eq!(empty["data"]["total"], 3);
    assert!(empty["data"]["items"].as_array().unwrap().is_empty());
}
