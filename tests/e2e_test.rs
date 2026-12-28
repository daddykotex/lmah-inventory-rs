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

// ---------------------------------------------------------------------------
// Factures: one scenario per facture type.
// ---------------------------------------------------------------------------

/// "Alana", a wedding dress in the vanilla database (1150.00$).
const ALANA_ID: i64 = 64;

/// Parse the facture id out of `/factures/{id}{rest}`.
fn facture_id(path: &str) -> Result<i64> {
    path.strip_prefix("/factures/")
        .and_then(|rest| rest.split(['/', '?']).next())
        .and_then(|id| id.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("not a facture page: {path}"))
}

/// From the facture list, open "Créer une nouvelle facture" and pick a type.
async fn start_facture(ui: &Ui, facture_type: &str) -> Result<()> {
    ui.goto("/factures").await?;
    ui.click("button[data-target='#create-facture']").await?;
    ui.click_and_wait(&format!(
        "#create-facture a[href='/factures/new?facture-type={facture_type}']"
    ))
    .await?;
    anyhow::ensure!(ui.path().await? == format!("/factures/new?facture-type={facture_type}"));
    Ok(())
}

/// Pick an existing client from the facture's client table.
async fn choose_client(ui: &Ui, client_id: i64, search: &str) -> Result<i64> {
    ui.fill("#search", search).await?;
    ui.click_and_wait(&format!(
        "form:has(input[name='selected-client'][value='{client_id}']) button[type=submit]"
    ))
    .await?;
    let path = ui.path().await?;
    anyhow::ensure!(
        path.ends_with("/select-event?success=true"),
        "after choosing a client: {path}"
    );
    facture_id(&path)
}

/// Go to the transactions page, record a payment and check the totals add up.
async fn pay(ui: &Ui, facture: i64, amount: &str, payment_type: &str) -> Result<()> {
    ui.click_and_wait(&format!("a[href='/factures/{facture}/transactions']"))
        .await?;
    let paid_before = ui.summary_cents("Total des paiements enregistrés:").await?;
    ui.click("#add-payment").await?;
    ui.fill("#new-payment-amount", amount).await?;
    ui.select("#new-payment-type", payment_type).await?;
    ui.click_and_wait("#payment-form button[type=submit]")
        .await?;
    anyhow::ensure!(
        ui.path().await? == format!("/factures/{facture}/transactions?success=true"),
        "after saving the payment: {}",
        ui.path().await?
    );
    let text = ui.text("table.payments-refunds").await?;
    anyhow::ensure!(text.contains(payment_type), "payment not listed: {text:?}");

    let total = ui.summary_cents("Total:").await?;
    let paid = ui.summary_cents("Total des paiements enregistrés:").await?;
    let balance = ui.summary_cents("Solde à payer:").await?;
    anyhow::ensure!(
        paid == paid_before + dollars_to_cents(amount)?,
        "paid {paid} after paying {amount} on top of {paid_before}"
    );
    anyhow::ensure!(
        balance == total - paid,
        "balance {balance} != total {total} - paid {paid}"
    );
    Ok(())
}

/// From the client step of a new facture, create the client on the spot.
/// Returns the new facture's id.
async fn new_client_in_flow(
    ui: &Ui,
    facture_type: &str,
    first: &str,
    last: &str,
    phone_digits: &str,
) -> Result<i64> {
    ui.click_and_wait(&format!(
        "a[href='/factures/new/new-client?facture-type={facture_type}']"
    ))
    .await?;
    ui.fill("#firstname", first).await?;
    ui.fill("#lastname", last).await?;
    ui.fill("#phone1", phone_digits).await?;
    ui.click_and_wait("form.client-form button[type=submit]")
        .await?;
    let path = ui.path().await?;
    anyhow::ensure!(path.ends_with("/select-event?success=true"), "{path}");
    facture_id(&path)
}

/// From the event step of a new facture, create the event on the spot.
async fn new_event_in_flow(
    ui: &Ui,
    facture: i64,
    event_type: &str,
    name: &str,
    date: &str,
) -> Result<()> {
    ui.click_and_wait(&format!("a[href='/factures/{facture}/new-event']"))
        .await?;
    ui.select("#type", event_type).await?;
    ui.fill("#name", name).await?;
    ui.fill("#date", date).await?;
    ui.press("#date", "Escape").await?; // close the date picker
    ui.click_and_wait("form.evenement-form button[type=submit]")
        .await?;
    anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items?success=true"));
    anyhow::ensure!(
        ui.text("body").await?.contains(name),
        "event not shown on the facture"
    );
    Ok(())
}

/// From the facture items page, add the "Alana" wedding dress (not a floor
/// model, so it has to be ordered) with measurements.
async fn add_alana(ui: &Ui, facture: i64, client_name: &str) -> Result<()> {
    ui.click_and_wait(&format!("a[href^='/factures/{facture}/add-item']"))
        .await?;
    // Only wedding dresses, filtered by name.
    for other in ["mom", "bal", "bouq", "other"] {
        ui.click(&format!("input.product-type-checkbox[value='{other}']"))
            .await?;
    }
    ui.fill("#search", "Alana").await?;
    ui.click_and_wait(&format!(
        ".one-product-card:has(a[href$='/add-item/{ALANA_ID}']) .card"
    ))
    .await?;
    anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/add-item/{ALANA_ID}"));
    anyhow::ensure!(
        ui.value("#price").await? == "1150.00",
        "price not pre-filled"
    );

    ui.fill("#size", "8").await?;
    ui.fill("#chest", "36").await?;
    ui.fill("#waist", "28").await?;
    ui.fill("#hips", "38").await?;
    ui.fill("#color", "Ivoire").await?;
    ui.click("button.set-client-name").await?;
    anyhow::ensure!(ui.value("#beneficiary").await? == client_name);
    ui.select("#notes-formula", "Taille demandée").await?;
    anyhow::ensure!(ui.value("#notes").await?.contains("taille plus petite"));
    ui.click_and_wait("form.itemform button[type=submit]")
        .await?;
    anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items?success=true"));
    anyhow::ensure!(ui.text("main").await?.contains("Alana"), "item not listed");
    anyhow::ensure!(ui.summary("Sous-total:").await? == "1150.00");
    Ok(())
}

/// A date `days` from today, as `YYYY-MM-DD`. Event dates must not be in the
/// past, so scenarios don't hard-code them.
fn days_from_now(days: i64) -> String {
    (time::OffsetDateTime::now_utc().date() + time::Duration::days(days)).to_string()
}

fn dollars_to_cents(amount: &str) -> Result<i64> {
    let (d, c) = amount.split_once('.').unwrap_or((amount, "0"));
    Ok(d.parse::<i64>()? * 100 + format!("{c:0<2}").parse::<i64>()?)
}

/// Product facture: new client created inside the flow, no event, a wedding
/// dress with measurements, then a partial payment.
#[tokio::test(flavor = "multi_thread")]
async fn product_facture() -> Result<()> {
    let app = TestApp::spawn().await?;
    let ui = Ui::login(&app.base).await?;

    ui.scenario("product_facture", async {
        start_facture(&ui, "Product").await?;

        // No existing client: create one from the facture flow.
        let facture = new_client_in_flow(&ui, "Product", "Julie", "Gagnon", "5145550101").await?;

        ui.click_and_wait("a.btn-warning[href$='/items']").await?; // Aucun événement
        anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items"));

        add_alana(&ui, facture, "Julie Gagnon").await?;

        pay(&ui, facture, "500.00", "Visa").await?;

        let (ftype, event_id, first): (String, Option<i64>, String) = sqlx::query_as(
            "SELECT f.facture_type, f.event_id, c.first_name
             FROM factures f JOIN clients c ON c.id = f.client_id WHERE f.id = ?",
        )
        .bind(facture)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(ftype == "Product" && event_id.is_none() && first == "Julie");
        let (product, price, size, beneficiary): (i64, i64, Option<String>, Option<String>) =
            sqlx::query_as(
                "SELECT product_id, price, size, beneficiary FROM facture_items WHERE facture_id = ?",
            )
            .bind(facture)
            .fetch_one(&app.pool)
            .await?;
        anyhow::ensure!(product == ALANA_ID && price == 115_000);
        anyhow::ensure!(size.as_deref() == Some("8"));
        anyhow::ensure!(beneficiary.as_deref() == Some("Julie Gagnon"));
        Ok(())
    })
    .await
}

/// Location facture: existing client, a new event created from the flow,
/// a rental with the default insurance, then a cash payment.
#[tokio::test(flavor = "multi_thread")]
async fn location_facture() -> Result<()> {
    let app = TestApp::spawn().await?;
    let client = app.seed_client("Sophie", "Roy", "(450) 555-0102").await?;
    let ui = Ui::login(&app.base).await?;

    ui.scenario("location_facture", async {
        start_facture(&ui, "Location").await?;
        let facture = choose_client(&ui, client, "Roy").await?;

        // Create the event from the facture flow.
        new_event_in_flow(
            &ui,
            facture,
            "Mariage",
            "Mariage Roy-Lavoie",
            &days_from_now(180),
        )
        .await?;

        // Location factures go straight to the "Location" item form.
        ui.click_and_wait(&format!("a[href^='/factures/{facture}/add-item']"))
            .await?;
        let location_product: i64 =
            sqlx::query_scalar("SELECT id FROM products WHERE name = 'Location'")
                .fetch_one(&app.pool)
                .await?;
        anyhow::ensure!(
            ui.path().await? == format!("/factures/{facture}/add-item/{location_product}")
        );
        anyhow::ensure!(
            ui.value("#insurance").await? == "25.00",
            "default insurance"
        );
        ui.fill("#price", "150.00").await?;
        ui.click("button.set-client-name").await?;
        ui.click_and_wait("form.itemform button[type=submit]")
            .await?;
        anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items?success=true"));
        // Price plus insurance.
        anyhow::ensure!(ui.summary("Sous-total:").await? == "175.00");

        pay(&ui, facture, "100.00", "Argent comptant").await?;

        let (ftype, event_name): (String, String) = sqlx::query_as(
            "SELECT f.facture_type, e.name
             FROM factures f JOIN events e ON e.id = f.event_id WHERE f.id = ?",
        )
        .bind(facture)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(ftype == "Location" && event_name == "Mariage Roy-Lavoie");
        let (price, insurance, beneficiary): (i64, Option<i64>, Option<String>) = sqlx::query_as(
            "SELECT price, insurance, beneficiary FROM facture_items WHERE facture_id = ?",
        )
        .bind(facture)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(price == 15_000 && insurance == Some(2_500));
        anyhow::ensure!(beneficiary.as_deref() == Some("Sophie Roy"));
        Ok(())
    })
    .await
}

/// Alteration facture: existing client linked to an existing event, an
/// alteration with a dollar rebate and a note template, paid in full.
#[tokio::test(flavor = "multi_thread")]
async fn alteration_facture() -> Result<()> {
    let app = TestApp::spawn().await?;
    let client = app
        .seed_client("Isabelle", "Côté", "(819) 555-0103")
        .await?;
    let event = app
        .seed_event("Bal Polyvalente 2027", "Bal de graduation", "2027-06-20")
        .await?;
    let ui = Ui::login(&app.base).await?;

    ui.scenario("alteration_facture", async {
        start_facture(&ui, "Alteration").await?;
        let facture = choose_client(&ui, client, "Côté").await?;

        // Link the existing event.
        ui.fill("#search", "Polyvalente").await?;
        ui.click_and_wait(&format!(
            "form:has(input[name='selected-event'][value='{event}']) button[type=submit]"
        ))
        .await?;
        anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items"));

        // Alteration factures go straight to the "Altération" item form.
        ui.click_and_wait(&format!("a[href^='/factures/{facture}/add-item']"))
            .await?;
        anyhow::ensure!(ui.path().await?.contains("/add-item/"));
        ui.fill("#price", "80.00").await?;
        ui.fill("#rebate-dollar", "10.00").await?;
        ui.select("#notes-formula", "Bord de robe").await?;
        anyhow::ensure!(ui.value("#notes").await? == "Bord de robe");
        ui.click_and_wait("form.itemform button[type=submit]")
            .await?;
        anyhow::ensure!(ui.path().await? == format!("/factures/{facture}/items?success=true"));
        // Price minus rebate.
        anyhow::ensure!(ui.summary("Sous-total:").await? == "70.00");

        // Pay the whole balance.
        let balance = ui.summary("Solde à payer:").await?;
        pay(&ui, facture, &balance, "Interac").await?;
        anyhow::ensure!(ui.summary("Solde à payer:").await? == "0.00");

        let (ftype, event_id): (String, Option<i64>) =
            sqlx::query_as("SELECT facture_type, event_id FROM factures WHERE id = ?")
                .bind(facture)
                .fetch_one(&app.pool)
                .await?;
        anyhow::ensure!(ftype == "Alteration" && event_id == Some(event));
        let (price, rebate, notes): (i64, Option<i64>, Option<String>) = sqlx::query_as(
            "SELECT price, rebate_dollar, notes FROM facture_items WHERE facture_id = ?",
        )
        .bind(facture)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(price == 8_000 && rebate == Some(1_000));
        anyhow::ensure!(notes.as_deref() == Some("Bord de robe"));
        Ok(())
    })
    .await
}

/// The full life of a product facture: new client and new event created in
/// the flow, a dress to order, a deposit, every status of the order recorded
/// up to the final one, then the remaining balance paid.
#[tokio::test(flavor = "multi_thread")]
async fn product_facture_full_lifecycle() -> Result<()> {
    let app = TestApp::spawn().await?;
    let ui = Ui::login(&app.base).await?;

    ui.scenario("product_facture_full_lifecycle", async {
        start_facture(&ui, "Product").await?;
        let facture =
            new_client_in_flow(&ui, "Product", "Émilie", "Bergeron", "4185550104").await?;
        let wedding = days_from_now(240);
        new_event_in_flow(&ui, facture, "Mariage", "Mariage Bergeron-Fortin", &wedding).await?;
        add_alana(&ui, facture, "Émilie Bergeron").await?;

        // Deposit.
        pay(&ui, facture, "400.00", "Mastercard").await?;

        // Open the item.
        ui.click_and_wait(&format!("a[href='/factures/{facture}/items']"))
            .await?;
        ui.click_and_wait(&format!("a.btn[href^='/factures/{facture}/items/']"))
            .await?;
        let path = ui.path().await?;
        let item: i64 = path
            .rsplit('/')
            .next()
            .and_then(|id| id.parse().ok())
            .ok_or_else(|| anyhow::anyhow!("not an item page: {path}"))?;
        let history = "table.table-borderless";
        anyhow::ensure!(
            ui.text(history).await?.contains("1. À commander"),
            "a dress that isn't a floor model starts as to-order: {:?}",
            ui.text(history).await?
        );

        // Walk the to-order flow to its final state:
        // (transition offered in the modal, date, resulting history line)
        let steps = [
            (
                "Enregister une date de commande",
                "2026-01-10",
                "2. Commande placée le: 2026-01-10",
            ),
            (
                "Enregistrer une date attendue de livraison",
                "2026-02-15",
                "3. Livraison attendue le:: 2026-02-15",
            ),
            (
                "Enregister une date de réception",
                "2026-03-01",
                "4. Date de réception: 2026-03-01",
            ),
            (
                "Enregistrer une date de sortie",
                "2026-05-20",
                "5. Sortie le: 2026-05-20",
            ),
        ];
        let change_status = format!("button[data-target='#state-modal-{item}']");
        for (transition, date, recorded) in steps {
            ui.click(&change_status).await?;
            ui.select(&format!("#type-{item}"), transition).await?;
            ui.fill(&format!("#date-{item}"), date).await?;
            ui.press(&format!("#date-{item}"), "Escape").await?;
            ui.click_and_wait(&format!("#state-modal-{item} button[type=submit]"))
                .await?;
            anyhow::ensure!(
                ui.path().await? == format!("/factures/{facture}/items/{item}?success=true"),
                "after recording {transition:?}: {}",
                ui.path().await?
            );
            let text = ui.text(history).await?;
            anyhow::ensure!(text.contains(recorded), "missing {recorded:?} in {text:?}");
        }
        // "Sortie" is final: nothing left to record.
        anyhow::ensure!(
            ui.is_disabled(&change_status).await?,
            "status change still possible after the final state"
        );

        // Pay the rest.
        ui.click_and_wait(&format!("a[href='/factures/{facture}/items']"))
            .await?;
        let balance = ui.summary("Solde à payer:").await?;
        pay(&ui, facture, &balance, "Interac").await?;
        anyhow::ensure!(ui.summary("Solde à payer:").await? == "0.00");

        let statuts: Vec<(String, String)> = sqlx::query_as(
            "SELECT statut_type, date FROM statuts WHERE facture_item_id = ? ORDER BY id",
        )
        .bind(item)
        .fetch_all(&app.pool)
        .await?;
        let expected = [
            ("PlaceOrder", "2026-01-10"),
            ("RecordExpectedDeliveryDate", "2026-02-15"),
            ("RecordReceptionDate", "2026-03-01"),
            ("RecordingOutDate", "2026-05-20"),
        ];
        anyhow::ensure!(
            statuts
                .iter()
                .map(|(t, d)| (t.as_str(), d.as_str()))
                .eq(expected),
            "statuts = {statuts:?}"
        );
        let (event_name, payments): (String, i64) = sqlx::query_as(
            "SELECT e.name, (SELECT COUNT(*) FROM payments p WHERE p.facture_id = f.id)
             FROM factures f JOIN events e ON e.id = f.event_id WHERE f.id = ?",
        )
        .bind(facture)
        .fetch_one(&app.pool)
        .await?;
        anyhow::ensure!(event_name == "Mariage Bergeron-Fortin" && payments == 2);
        Ok(())
    })
    .await
}
