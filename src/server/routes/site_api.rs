//! Machine-to-machine JSON API exposing the public-site product lists (same
//! bytes as `cli sync-site`). Authenticated with a bearer token compared in
//! constant time against `LMAH_SITE_API_SECRET`; not behind the cookie session.

use axum::{
    Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use sqlx::SqlitePool;
use subtle::ConstantTimeEq;

use crate::server::{
    routes::{RouterConfig, bootstrap::AppState, errors::AppError},
    services::site_export::render_site_json,
};

/// Returns true only when the request carries `Authorization: Bearer <secret>`.
/// An empty secret never authorizes (defense in depth; the server refuses to
/// start without a non-empty one).
fn is_authorized(headers: &HeaderMap, secret: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    let Some(provided) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    provided.as_bytes().ct_eq(secret.as_bytes()).into()
}

async fn get_site_json(
    State(config): State<RouterConfig>,
    State(db_pool): State<SqlitePool>,
    Path(file_stem): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let secret = config.site_api_secret();
    if !is_authorized(&headers, &secret) {
        return Ok(StatusCode::UNAUTHORIZED.into_response());
    }

    let Some(render) = render_site_json(&db_pool, &file_stem).await? else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    for msg in &render.skipped {
        eprintln!("site_api {}: {}", file_stem, msg);
    }

    Ok((
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json")],
        render.json,
    )
        .into_response())
}

pub fn site_api_router() -> Router<AppState> {
    Router::new().route("/api/site/{file_stem}", get(get_site_json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers_with(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Ok(value) = HeaderValue::from_str(&format!("Bearer {token}")) {
            headers.insert(header::AUTHORIZATION, value);
        }
        headers
    }

    #[test]
    fn empty_secret_never_authorizes() {
        assert!(!is_authorized(&headers_with(""), ""));
    }

    #[test]
    fn matching_secret_authorizes() {
        assert!(is_authorized(&headers_with("abc"), "abc"));
        assert!(!is_authorized(&headers_with("abd"), "abc"));
    }
}
