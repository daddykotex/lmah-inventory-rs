//! End-to-end user scenarios, driven through headless Chrome.
//!
//! Each test starts the full application in-process on a fresh copy of
//! `tests/fixtures/test.db` (products and config only, no customer data), so
//! scenarios can create whatever they need without touching real data.
//!
//! Gated behind the `live-tests` feature (it needs chromiumoxide and a local
//! Chrome). Run with:
//!   cargo test --features live-tests --test e2e_test
//! Watch it in a real window with `E2E_HEADFUL=1`. On failure a screenshot is
//! saved under `target/e2e-screenshots/`.

mod e2e;
#[expect(
    dead_code,
    reason = "shared fixtures; e2e only uses make_state_with_test_mode"
)]
mod fixtures;

use anyhow::Result;
use e2e::{app::TestApp, ui::Ui};

#[tokio::test(flavor = "multi_thread")]
async fn create_a_client() -> Result<()> {
    let app = TestApp::spawn().await?;
    let ui = Ui::login(&app.base).await?;

    ui.scenario("create_a_client", async {
        // From the client list, open the new-client form.
        ui.goto("/clients").await?;
        ui.click_and_wait("a[href='/clients/new']").await?;
        anyhow::ensure!(ui.path().await? == "/clients/new");

        ui.fill("#firstname", "Marie").await?;
        ui.fill("#lastname", "Tremblay").await?;
        ui.fill("#street", "123 rue Principale").await?;
        ui.fill("#city", "Sherbrooke").await?;
        // Digits only: the input mask formats them as the user types.
        ui.fill("#phone1", "8195551234").await?;
        anyhow::ensure!(
            ui.value("#phone1").await?.starts_with("(819) 555-1234"),
            "phone mask did not format input: {:?}",
            ui.value("#phone1").await?
        );

        ui.click_and_wait("form.client-form button[type=submit]")
            .await?;

        // Lands on the new client's page with a success flag...
        let path = ui.path().await?;
        let id: i64 = path
            .strip_prefix("/clients/")
            .and_then(|rest| rest.strip_suffix("?success=true"))
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("unexpected redirect after save: {path}"))?;

        // ...showing the saved values back in the edit form.
        anyhow::ensure!(ui.value("#firstname").await? == "Marie");
        anyhow::ensure!(ui.value("#lastname").await? == "Tremblay");
        anyhow::ensure!(ui.value("#city").await? == "Sherbrooke");

        // It is persisted.
        let (first, last, street, city, phone1): (
            String,
            String,
            Option<String>,
            Option<String>,
            String,
        ) = sqlx::query_as(
            "SELECT first_name, last_name, street, city, phone1 FROM clients WHERE id = ?",
        )
        .bind(id)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(first == "Marie" && last == "Tremblay");
        anyhow::ensure!(street.as_deref() == Some("123 rue Principale"));
        anyhow::ensure!(city.as_deref() == Some("Sherbrooke"));
        anyhow::ensure!(phone1.starts_with("(819) 555-1234"), "phone1 = {phone1:?}");

        // And it shows up in the client list.
        ui.goto("/clients").await?;
        let list = ui.text("main").await?;
        anyhow::ensure!(
            list.contains("Tremblay") && list.contains("Marie"),
            "new client missing from /clients"
        );
        Ok(())
    })
    .await
}
