//! Builds the public-site JSON files (one per ordering table) consumed by the
//! Hugo site. Shared by the `sync-site` CLI command and the `/api/site/*`
//! HTTP endpoints so both produce byte-identical output.

use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::Value;
use sqlx::SqlitePool;

/// (ordering table, output file stem). The ordering table drives both
/// membership and display order (ORDER BY position ASC).
pub const OUTPUTS: &[(&str, &str)] = &[
    ("robes_de_mariees", "robes_de_mariees"),
    ("robes_de_bal", "robes_de_bals"),
    ("robes_de_meres", "robes_de_meres"),
];

/// Resolve an output file stem (e.g. `robes_de_bals`) to its ordering table.
pub fn order_table_for_stem(file_stem: &str) -> Option<&'static str> {
    OUTPUTS
        .iter()
        .find(|(_, stem)| *stem == file_stem)
        .map(|(table, _)| *table)
}

/// One row returned by the SQL query below.
#[derive(Debug, sqlx::FromRow)]
struct ProductImageRow {
    product_id: i64,
    name: String,
    price: Option<i64>,
    liquidation: bool,
    image_id: Option<i64>,
    image_url: Option<String>,
}

/// Shape written to the JSON file. `prixWow` is `true` when liquidation, else
/// serialized as `null` (matches the Python script's output).
#[derive(Debug, Serialize)]
struct SiteEntry {
    id: String,
    name: String,
    price: i64,
    #[serde(rename = "reducedPrice")]
    reduced_price: i64,
    #[serde(rename = "prixWow")]
    prix_wow: Value,
    #[serde(rename = "imageSrc")]
    image_src: String,
    #[serde(rename = "imageId")]
    image_id: String,
}

/// Result of rendering one site JSON file.
#[derive(Debug)]
pub struct SiteRender {
    /// Pretty-printed JSON (4-space indent), exactly what gets written to disk.
    pub json: Vec<u8>,
    /// Number of entries in the JSON array.
    pub entry_count: usize,
    /// Human-readable reasons for each product that was skipped.
    pub skipped: Vec<String>,
}

/// Render the site JSON for `file_stem` (one of the stems in [`OUTPUTS`]).
/// Returns `Ok(None)` when the stem is unknown.
pub async fn render_site_json(pool: &SqlitePool, file_stem: &str) -> Result<Option<SiteRender>> {
    let Some(order_table) = order_table_for_stem(file_stem) else {
        return Ok(None);
    };
    let rows = query_rows(pool, order_table).await?;
    let (entries, skipped) = build_entries(rows);
    let json = serialize(&entries)?;
    Ok(Some(SiteRender {
        json,
        entry_count: entries.len(),
        skipped,
    }))
}

async fn query_rows(pool: &SqlitePool, order_table: &str) -> Result<Vec<ProductImageRow>> {
    // The table name always comes from the OUTPUTS constant (resolved via
    // `order_table_for_stem`), so string interpolation here is safe.
    let sql = format!(
        r#"
        SELECT p.id       AS product_id,
               p.name     AS name,
               p.price    AS price,
               p.liquidation AS liquidation,
               pi.id      AS image_id,
               pi.url     AS image_url
        FROM {order_table} o
        JOIN products p ON p.id = o.product_id
        LEFT JOIN product_images pi ON pi.product_id = p.id
        ORDER BY o.position ASC,
                 CASE pi.position WHEN 'front' THEN 0 WHEN 'back' THEN 1 ELSE 2 END
        "#
    );
    let rows: Vec<ProductImageRow> = sqlx::query_as(&sql)
        .fetch_all(pool)
        .await
        .with_context(|| format!("Failed to query products from {}", order_table))?;

    Ok(rows)
}

fn build_entries(rows: Vec<ProductImageRow>) -> (Vec<SiteEntry>, Vec<String>) {
    let mut entries = Vec::with_capacity(rows.len());
    let mut skipped = Vec::new();
    for row in rows {
        let (Some(image_id), Some(image_src)) = (row.image_id, row.image_url) else {
            skipped.push(format!(
                "skip product {} ({}): no image on file",
                row.product_id, row.name
            ));
            continue;
        };
        let Some(price_cents) = row.price else {
            skipped.push(format!(
                "skip product {} ({}): price is null",
                row.product_id, row.name
            ));
            continue;
        };

        entries.push(SiteEntry {
            id: row.product_id.to_string(),
            name: row.name,
            price: price_cents / 100,
            reduced_price: -1,
            prix_wow: if row.liquidation {
                Value::Bool(true)
            } else {
                Value::Null
            },
            image_src,
            image_id: image_id.to_string(),
        });
    }
    (entries, skipped)
}

fn serialize(entries: &[SiteEntry]) -> Result<Vec<u8>> {
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut buf = Vec::new();
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, formatter);
    entries
        .serialize(&mut ser)
        .context("Failed to serialize entries to JSON")?;
    Ok(buf)
}
