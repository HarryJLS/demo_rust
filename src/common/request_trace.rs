//! 请求级 traceId：HTTP 头传递、日志 span、异步任务上下文。

use std::{future::Future, time::Instant};

use axum::{
    extract::Request,
    http::{HeaderMap, HeaderValue},
    middleware::Next,
    response::Response,
};
use tokio::task::JoinHandle;
use tracing::{instrument::WithSubscriber, Instrument};
use uuid::Uuid;

use super::logging;

#[cfg(test)]
mod tests;

/// 入站请求、出站请求和响应共用的链路头名称。
pub const TRACE_ID_HEADER: &str = "x-trace-id";
const MAX_TRACE_ID_LENGTH: usize = 128;

/// 生成 UUID v4 的无横杠形式：32 位小写十六进制字符串。
pub fn generate_trace_id() -> String {
    Uuid::new_v4().simple().to_string()
}

// 上下文绑定到被 scope 包裹的 future，任务切换或并发请求不会串用 ID。
tokio::task_local! {
    static CURRENT_TRACE: TraceContext;
}

/// 可通过 `Extension<TraceContext>` 提取，也可通过 `current()` 在业务层获取。
#[derive(Debug, Clone)]
pub struct TraceContext {
    header_value: HeaderValue,
}

impl TraceContext {
    fn from_headers(headers: &HeaderMap) -> Self {
        // 只接受单个合法值；重复头也重新生成 ID，避免上下游选取不同的值。
        let mut values = headers.get_all(TRACE_ID_HEADER).iter();
        let value = values.next().filter(|value| {
            value.to_str().is_ok_and(|id| {
                !id.is_empty()
                    && id.len() <= MAX_TRACE_ID_LENGTH
                    && id.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    })
            })
        });
        let header_value = match (value, values.next()) {
            (Some(value), None) => value.clone(),
            _ => HeaderValue::from_str(&generate_trace_id())
                .expect("UUID is a valid HTTP header value"),
        };
        Self { header_value }
    }

    /// 返回已校验的 ASCII traceId；合法上游 ID 不要求符合 UUID 格式。
    pub fn as_str(&self) -> &str {
        self.header_value
            .to_str()
            .expect("traceId is validated ASCII")
    }

    /// 向下游 HTTP 请求头注入同一 traceId，覆盖旧值。
    pub fn inject_into(&self, headers: &mut HeaderMap) {
        headers.insert(TRACE_ID_HEADER, self.header_value.clone());
    }
}

/// 当前请求的上下文。请求外返回 None，不会读取到其他请求的 traceId。
pub fn current() -> Option<TraceContext> {
    CURRENT_TRACE.try_with(Clone::clone).ok()
}

/// 创建继承当前 traceId 和日志 span 的异步任务。
/// 同时继承当前 subscriber，保证使用局部日志订阅器时任务日志仍被采集。
/// 普通 tokio::spawn 不会自动继承此上下文；任务返回值和错误仍由调用方处理。
pub fn spawn<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    // 在父任务中获取上下文；进入新任务后再读取就无法继承父任务的局部值。
    let context = current();
    tokio::spawn(
        async move {
            match context {
                Some(context) => CURRENT_TRACE.scope(context, future).await,
                None => future.await,
            }
        }
        .in_current_span()
        .with_current_subscriber(),
    )
}

/// 为任意 axum Router 添加请求日志和 traceId 传递。
pub async fn middleware(mut request: Request, next: Next) -> Response {
    let context = TraceContext::from_headers(request.headers());
    context.inject_into(request.headers_mut());
    request.extensions_mut().insert(context.clone());
    // 每个 HTTP 请求独立建根 span，下游请求通过 trace_id 与上游关联。
    let span = tracing::info_span!(
        parent: None,
        "http_request",
        trace_id = context.as_str(),
        method = %request.method(),
        path = request.uri().path(),
    );

    CURRENT_TRACE
        .scope(context.clone(), async move {
            let start = Instant::now();
            logging::debug!("request started");
            let mut response = next.run(request).await;
            // 统一在返回时写入，业务错误、框架拒绝和异常兜底响应也携带 ID。
            context.inject_into(response.headers_mut());
            let status = response.status().as_u16();
            let latency_ms = start.elapsed().as_secs_f64() * 1000.0;
            if response.status().is_server_error() {
                logging::error!(status, latency_ms, "request finished");
            } else if response.status().is_client_error() {
                logging::warn!(status, latency_ms, "request finished");
            } else {
                logging::info!(status, latency_ms, "request finished");
            }
            response
        })
        // 在 future 每次被 poll 时进入 span，避免跨 await 持有 enter guard。
        .instrument(span)
        .await
}
