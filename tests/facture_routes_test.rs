mod fixtures;
mod http;

use axum::http::StatusCode;
use http::helpers::*;
use insta::assert_snapshot;
use lmah_inventory_rs::server::{database::insert::Insertable, routes::factures::facture_router};
use tower::ServiceExt;

use crate::fixtures::{
    clients::ClientFixture,
    factures::{
        FactureFixture, FactureItemFixture, ProductFixture, ProductTypeFixture, StatutFixture,
    },
    make_state,
};

#[tokio::test]
async fn test_list_factures_empty() {
    let pool = create_test_db().await.unwrap();
    let app = facture_router().with_state(make_state(pool).await);
    let request = get_request("/factures");

    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let body = body_to_string(response.into_body()).await;
    assert_snapshot!("list_factures_empty", body);
}

#[tokio::test]
async fn test_list_factures_with_data() {
    let pool = create_test_db().await.unwrap();
    let mut tx = pool.begin().await.unwrap();

    // Insert client
    let client_id = ClientFixture::alice()
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a client id after insert");

    // Insert product type
    ProductTypeFixture::wedding_dress()
        .insert_one(&mut tx)
        .await
        .unwrap();

    // Insert product
    let product_id = ProductFixture::evening_dress()
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a product id after insert");

    // Link product to product type
    sqlx::query("INSERT INTO product_product_types (product_id, product_type_name) VALUES (?, ?)")
        .bind(product_id)
        .bind("Robe de mariée")
        .execute(&mut *tx)
        .await
        .expect("Unable to link product to product type");

    // Insert facture
    let facture_id = FactureFixture::simple_product_facture(client_id, product_id)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture id after insert");

    // Insert facture item
    let facture_item_id = FactureItemFixture::product_item(facture_id, product_id)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture item id after insert");

    // Insert statut
    StatutFixture::recording_out_date(facture_id, facture_item_id)
        .insert_one(&mut tx)
        .await
        .unwrap();

    // Insert a cancelled facture with its own item and statut: it must not appear in the listing
    let cancelled_facture_id = FactureFixture::cancelled_product_facture(client_id)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture id after insert");
    let cancelled_item_id = FactureItemFixture::product_item(cancelled_facture_id, product_id)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture item id after insert");
    StatutFixture::recording_out_date(cancelled_facture_id, cancelled_item_id)
        .insert_one(&mut tx)
        .await
        .unwrap();

    tx.commit().await.expect("Unable to commit the transaction");

    let app = facture_router().with_state(make_state(pool).await);
    let request = get_request("/factures");

    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = body_to_string(response.into_body()).await;

    if status != StatusCode::OK {
        eprintln!("Error response body: {}", body);
    }
    assert_eq!(status, StatusCode::OK);

    assert!(body.contains("INV-001")); // Check for paper_ref from fixture
    assert!(!body.contains("INV-CANCELLED")); // Cancelled factures are filtered out
    assert_snapshot!("list_factures_with_data", body);
}

/// Inserts a client and a facture without items, so its balance is 0.
async fn facture_with_zero_balance(pool: &sqlx::SqlitePool) -> i64 {
    let mut tx = pool.begin().await.unwrap();
    let client_id = ClientFixture::alice()
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a client id after insert");
    let facture_id = FactureFixture::simple_product_facture(client_id, 0)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture id after insert");
    tx.commit().await.unwrap();
    facture_id
}

#[tokio::test]
async fn test_create_payment_too_high_redirects_with_error() {
    let pool = create_test_db().await.unwrap();
    let facture_id = facture_with_zero_balance(&pool).await;

    let app = facture_router().with_state(make_state(pool).await);
    let request = post_form_request(
        &format!("/factures/{}/payments", facture_id),
        &[
            ("amount", "1.00"),
            ("date", "2026-03-15"),
            ("type", "Comptant"),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!(
            "/factures/{}/transactions?errorMsg=Le+montant+du+paiement+est+trop+%C3%A9lev%C3%A9.",
            facture_id
        )
    );
}

#[tokio::test]
async fn test_create_payment_invalid_amount_redirects_with_error() {
    let pool = create_test_db().await.unwrap();
    let facture_id = facture_with_zero_balance(&pool).await;

    let app = facture_router().with_state(make_state(pool).await);
    let request = post_form_request(
        &format!("/factures/{}/payments", facture_id),
        &[
            ("amount", "abc"),
            ("date", "2026-03-15"),
            ("type", "Comptant"),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!(
            "/factures/{}/transactions?errorMsg=Le+montant+est+invalide.",
            facture_id
        )
    );
}

#[tokio::test]
async fn test_create_payment_within_balance_succeeds() {
    let pool = create_test_db().await.unwrap();
    let facture_id = facture_with_zero_balance(&pool).await;

    let app = facture_router().with_state(make_state(pool).await);
    let request = post_form_request(
        &format!("/factures/{}/payments", facture_id),
        &[
            ("amount", "0.00"),
            ("date", "2026-03-15"),
            ("type", "Comptant"),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!("/factures/{}/transactions?success=true", facture_id)
    );
}

#[tokio::test]
async fn test_update_facture_invalid_date_redirects_with_error() {
    let pool = create_test_db().await.unwrap();
    let facture_id = facture_with_zero_balance(&pool).await;

    let app = facture_router().with_state(make_state(pool).await);
    let request = post_form_request(
        &format!("/factures/{}/update", facture_id),
        &[("date", ""), ("paper-ref", "INV-001")],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = get_redirect_location(&response).unwrap();
    assert!(
        location.starts_with(&format!("/factures/{}/items?errorMsg=", facture_id)),
        "unexpected location: {}",
        location
    );
}

/// Inserts a client, a product and a facture of `facture_type`, without items.
/// Returns (facture_id, product_id).
async fn empty_facture_of_type(pool: &sqlx::SqlitePool, facture_type: &str) -> (i64, i64) {
    let mut tx = pool.begin().await.unwrap();
    let client_id = ClientFixture::alice()
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a client id after insert");
    let product_id = ProductFixture::evening_dress()
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a product id after insert");
    let mut facture = FactureFixture::simple_product_facture(client_id, product_id);
    facture.facture_type = Some(facture_type.to_string());
    let facture_id = facture
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture id after insert");
    tx.commit().await.unwrap();
    (facture_id, product_id)
}

#[tokio::test]
async fn test_create_location_item_with_blank_optional_fields_succeeds() {
    let pool = create_test_db().await.unwrap();
    let (facture_id, product_id) = empty_facture_of_type(&pool, "Location").await;

    let app = facture_router().with_state(make_state(pool.clone()).await);
    let product_id = product_id.to_string();
    let facture_id_str = facture_id.to_string();
    let request = post_form_request(
        &format!("/factures/{}/items", facture_id),
        &[
            ("product-id", &product_id),
            ("facture-id", &facture_id_str),
            ("quantity", "1"),
            ("price", "100"),
            ("insurance", "25,00"),
            ("other-costs", ""),
            ("beneficiary", "Alice"),
            ("notes", ""),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let location = get_redirect_location(&response).unwrap();
    assert!(
        !location.contains("errorMsg"),
        "unexpected error: {location}"
    );

    let (price, insurance, other_costs, beneficiary): (i64, i64, Option<i64>, String) =
        sqlx::query_as(
            "SELECT price, insurance, other_costs, beneficiary FROM facture_items WHERE facture_id = ?",
        )
        .bind(facture_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        (price, insurance, other_costs, beneficiary.as_str()),
        (10000, 2500, None, "Alice")
    );
}

#[tokio::test]
async fn test_create_location_item_without_beneficiary_redirects_with_error() {
    let pool = create_test_db().await.unwrap();
    let (facture_id, product_id) = empty_facture_of_type(&pool, "Location").await;

    let app = facture_router().with_state(make_state(pool.clone()).await);
    let product_id = product_id.to_string();
    let request = post_form_request(
        &format!("/factures/{}/items", facture_id),
        &[
            ("product-id", &product_id),
            ("quantity", "1"),
            ("price", "100"),
            ("insurance", "25.00"),
            ("other-costs", ""),
            ("beneficiary", "  "),
            ("notes", ""),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!(
            "/factures/{}/items?errorMsg=Le+b%C3%A9n%C3%A9ficiaire+est+requis.",
            facture_id
        )
    );
    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM facture_items")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn test_create_item_without_price_redirects_with_error() {
    let pool = create_test_db().await.unwrap();
    let (facture_id, product_id) = empty_facture_of_type(&pool, "Alteration").await;

    let app = facture_router().with_state(make_state(pool).await);
    let product_id = product_id.to_string();
    let request = post_form_request(
        &format!("/factures/{}/items", facture_id),
        &[
            ("product-id", &product_id),
            ("quantity", "1"),
            ("price", ""),
            ("rebate-dollar", "0.00"),
        ],
    );
    let response = app.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!(
            "/factures/{}/items?errorMsg=Le+prix+unitaire+est+requis.",
            facture_id
        )
    );
}

#[tokio::test]
async fn test_update_item_state_uses_the_form_fields() {
    let pool = create_test_db().await.unwrap();
    let (facture_id, product_id) = empty_facture_of_type(&pool, "Product").await;
    let mut tx = pool.begin().await.unwrap();
    let item_id = FactureItemFixture::product_item(facture_id, product_id)
        .insert_one(&mut tx)
        .await
        .unwrap()
        .expect("Did not get a facture item id after insert");
    tx.commit().await.unwrap();

    let app = facture_router().with_state(make_state(pool.clone()).await);
    let url = format!("/factures/{}/items/{}/update-state", facture_id, item_id);

    // A blank date is refused
    let request = post_form_request(&url, &[("type", "PlaceOrder"), ("date", "")]);
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(
        get_redirect_location(&response)
            .unwrap()
            .contains("errorMsg=Aucune+date")
    );

    // The modal's `type` field is accepted
    let request = post_form_request(&url, &[("type", "PlaceOrder"), ("date", "2026-03-20")]);
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        get_redirect_location(&response).unwrap(),
        format!("/factures/{}/items/{}?success=true", facture_id, item_id)
    );
    let (statut_type, date): (String, String) =
        sqlx::query_as("SELECT statut_type, date FROM statuts WHERE facture_item_id = ?")
            .bind(item_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (statut_type.as_str(), date.as_str()),
        ("PlaceOrder", "2026-03-20")
    );
}
