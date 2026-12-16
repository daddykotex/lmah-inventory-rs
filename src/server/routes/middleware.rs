use axum::{
    body::Body,
    http::Request,
    middleware::Next,
    response::{IntoResponse, Redirect},
};
use axum_extra::extract::PrivateCookieJar;

use crate::server::routes::{
    auth::{UserData, signin_url},
    errors::AppError,
};

pub async fn check_auth(request: Request<Body>, next: Next) -> Result<impl IntoResponse, AppError> {
    if request
        .extensions()
        .get::<Option<UserData>>()
        .ok_or(anyhow::Error::msg(
            "check_auth: extensions have no UserData",
        ))?
        .is_some()
    {
        Ok(next.run(request).await)
    } else {
        // Path and query only: the page to come back to once signed in
        let return_url = request
            .uri()
            .path_and_query()
            .map(|pq| pq.as_str())
            .unwrap_or("/");
        Ok(Redirect::to(&signin_url(return_url)).into_response())
    }
}

pub async fn inject_user_data(
    cookie_jar: PrivateCookieJar,
    mut request: Request<Body>,
    next: Next,
) -> Result<impl IntoResponse, AppError> {
    if cookie_jar.get("user").is_some() {
        request.extensions_mut().insert(Some(UserData {}));
    }
    Ok(next.run(request).await)
}
