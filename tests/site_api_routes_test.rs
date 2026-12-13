mod fixtures;
mod http;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http::helpers::*;
use lmah_inventory_rs::server::routes::site_api::site_api_router;
use sqlx::SqlitePool;
use tower::ServiceExt;

use crate::fixtures::{TEST_SITE_API_SECRET as SECRET, make_state};

fn bearer_request(uri: &str, token: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(uri).method("GET");
    if let Some(token) = token {
        builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", token));
    }
    builder.body(Body::empty()).unwrap()
}

async fn app(pool: SqlitePool) -> axum::Router {
    site_api_router().with_state(make_state(pool).await)
}

/// Seed: product 1 (liquidation, front+back images), product 2 (no
/// liquidation, one image), product 3 (no image → skipped), product 4 (null
/// price → skipped). Ordering in robes_de_bal: 2, 1, 3, 4.
async fn seed(pool: &SqlitePool) {
    for sql in [
        "INSERT INTO products (id, name, price, liquidation) VALUES (1, 'Robe A', 123450, 1)",
        "INSERT INTO products (id, name, price, liquidation) VALUES (2, 'Robe B', 99900, 0)",
        "INSERT INTO products (id, name, price, liquidation) VALUES (3, 'Robe C', 10000, 0)",
        "INSERT INTO products (id, name, price, liquidation) VALUES (4, 'Robe D', NULL, 0)",
        "INSERT INTO product_images (id, product_id, url, filename, position) VALUES (11, 1, 'https://img/a-back.jpg', 'a-back.jpg', 'back')",
        "INSERT INTO product_images (id, product_id, url, filename, position) VALUES (10, 1, 'https://img/a-front.jpg', 'a-front.jpg', 'front')",
        "INSERT INTO product_images (id, product_id, url, filename, position) VALUES (20, 2, 'https://img/b.jpg', 'b.jpg', 'front')",
        "INSERT INTO product_images (id, product_id, url, filename, position) VALUES (40, 4, 'https://img/d.jpg', 'd.jpg', 'front')",
        "INSERT INTO robes_de_bal (position, product_id) VALUES (1, 2)",
        "INSERT INTO robes_de_bal (position, product_id) VALUES (2, 1)",
        "INSERT INTO robes_de_bal (position, product_id) VALUES (3, 3)",
        "INSERT INTO robes_de_bal (position, product_id) VALUES (4, 4)",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
}

#[tokio::test]
async fn test_site_api_no_header_is_401() {
    let pool = create_test_db().await.unwrap();
    let response = app(pool)
        .await
        .oneshot(bearer_request("/api/site/robes_de_mariees", None))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_site_api_wrong_token_is_401() {
    let pool = create_test_db().await.unwrap();
    let response = app(pool)
        .await
        .oneshot(bearer_request("/api/site/robes_de_mariees", Some("nope")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_site_api_non_bearer_scheme_is_401() {
    let pool = create_test_db().await.unwrap();
    let request = Request::builder()
        .uri("/api/site/robes_de_mariees")
        .header(header::AUTHORIZATION, SECRET)
        .body(Body::empty())
        .unwrap();
    let response = app(pool).await.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn test_site_api_unknown_stem_is_404() {
    let pool = create_test_db().await.unwrap();
    for stem in ["robes_de_bal", "products", "nope"] {
        let response = app(pool.clone())
            .await
            .oneshot(bearer_request(&format!("/api/site/{}", stem), Some(SECRET)))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "stem {}", stem);
    }
}

#[tokio::test]
async fn test_site_api_empty_list() {
    let pool = create_test_db().await.unwrap();
    let response = app(pool)
        .await
        .oneshot(bearer_request("/api/site/robes_de_meres", Some(SECRET)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_to_string(response.into_body()).await, "[]");
}

#[tokio::test]
async fn test_site_api_returns_site_json() {
    let pool = create_test_db().await.unwrap();
    seed(&pool).await;

    let response = app(pool)
        .await
        .oneshot(bearer_request("/api/site/robes_de_bals", Some(SECRET)))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get(header::CONTENT_TYPE).unwrap(),
        "application/json"
    );

    let body = body_to_string(response.into_body()).await;
    // Product 1 has two images (front first, then back) so it appears twice;
    // products 3 (no image) and 4 (null price) are skipped.
    let expected = r#"[
    {
        "id": "2",
        "name": "Robe B",
        "price": 999,
        "reducedPrice": -1,
        "prixWow": null,
        "imageSrc": "https://img/b.jpg",
        "imageId": "20"
    },
    {
        "id": "1",
        "name": "Robe A",
        "price": 1234,
        "reducedPrice": -1,
        "prixWow": true,
        "imageSrc": "https://img/a-front.jpg",
        "imageId": "10"
    },
    {
        "id": "1",
        "name": "Robe A",
        "price": 1234,
        "reducedPrice": -1,
        "prixWow": true,
        "imageSrc": "https://img/a-back.jpg",
        "imageId": "11"
    }
]"#;
    assert_eq!(body, expected);
}
