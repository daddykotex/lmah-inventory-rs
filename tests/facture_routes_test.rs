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
