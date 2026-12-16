mod fixtures;
mod http;

use axum::{Extension, Router, http::StatusCode, middleware};
use http::helpers::*;
use lmah_inventory_rs::server::routes::{
    auth::{UserData, auth_router},
    factures::facture_router,
    middleware::check_auth,
};
use tower::ServiceExt;

use crate::fixtures::make_state;

#[tokio::test]
async fn test_unauthenticated_redirects_to_signin_with_encoded_return_url() {
    let pool = create_test_db().await.unwrap();
    let app = Router::new()
        .merge(facture_router())
        .route_layer(middleware::from_fn(check_auth))
        .layer(Extension(None::<UserData>))
        .with_state(make_state(pool).await);

    let response = app
        .oneshot(get_request("/factures/1/transactions?a=1&b=2"))
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        "/signin?return_url=%2Ffactures%2F1%2Ftransactions%3Fa%3D1%26b%3D2"
    );
}

#[tokio::test]
async fn test_signin_page_keeps_return_url_in_form_action() {
    let pool = create_test_db().await.unwrap();
    let app = auth_router().with_state(make_state(pool).await);

    let response = app
        .oneshot(get_request(
            "/signin?return_url=%2Ffactures%2F1%2Ftransactions%3Fa%3D1%26b%3D2",
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let body = body_to_string(response.into_body()).await;
    assert!(
        body.contains(
            r#"action="/signin?return_url=%2Ffactures%2F1%2Ftransactions%3Fa%3D1%26b%3D2""#
        ),
        "form action not found in: {}",
        body
    );
}

#[tokio::test]
async fn test_signin_page_rejects_external_return_url() {
    let pool = create_test_db().await.unwrap();
    let app = auth_router().with_state(make_state(pool).await);

    let response = app
        .oneshot(get_request("/signin?return_url=https%3A%2F%2Fevil.example"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let body = body_to_string(response.into_body()).await;
    assert!(body.contains(r#"action="/signin?return_url=%2F""#));
    assert!(!body.contains("evil.example"));
}
