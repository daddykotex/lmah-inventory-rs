use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::cli::airtable_client::AirtableClient;
use crate::cli::import_airtable_backup::PRODUCT_VIEWS;

const PRODUCTS_TABLE: &str = "Produits";

pub struct BackupAirtableOptions {
    pub airtable_pat: String,
    pub airtable_url: String,
    pub out_dir: PathBuf,
}

/// Back up every table of the Airtable base into `out_dir`.
///
/// For each table, two files are written:
/// - `<table>.schema.json`: the table definition from the Metadata API
///   (id, name, primary field, fields with types/options, views).
/// - `<table>.data.json`: every record of the table, as returned by the
///   records API (`id`, `createdTime`, `fields`).
///
/// Additionally, `Produits.views.json` holds the record ids of the site's
/// gallery views ([`PRODUCT_VIEWS`]) in view order
/// (`{ "<view name>": ["rec...", ...] }`). Record data does not carry these
/// manual orderings, so they are saved separately.
pub async fn run(opts: BackupAirtableOptions) -> Result<()> {
    println!("LMAH Inventory - Airtable Backup");
    println!("================================");
    println!("Airtable: {}", opts.airtable_url);
    println!("Output:   {}", opts.out_dir.display());
    println!();

    let client = AirtableClient::new(opts.airtable_url, opts.airtable_pat);

    tokio::fs::create_dir_all(&opts.out_dir)
        .await
        .with_context(|| format!("Creating output directory {}", opts.out_dir.display()))?;

    println!("Listing tables...");
    let tables = client.list_tables().await?;
    println!("✓ Found {} tables\n", tables.len());

    let mut used_names: HashSet<String> = HashSet::new();

    for table in &tables {
        let id = table
            .get("id")
            .and_then(Value::as_str)
            .context("Table in metadata response has no id")?;
        let name = table.get("name").and_then(Value::as_str).unwrap_or(id);

        let file_stem = unique_file_stem(name, id, &mut used_names);

        print!("  {} ({})... ", name, id);
        // Fetch by table id: stable even if the table is renamed.
        let records = client
            .fetch_all_raw(id)
            .await
            .with_context(|| format!("Fetching records of table {}", name))?;

        let schema_path = opts.out_dir.join(format!("{}.schema.json", file_stem));
        let data_path = opts.out_dir.join(format!("{}.data.json", file_stem));
        write_json(&schema_path, table).await?;
        write_json(&data_path, &records).await?;

        if name == PRODUCTS_TABLE {
            let primary_field = table.get("primaryFieldId").and_then(Value::as_str);
            let mut views: serde_json::Map<String, Value> = serde_json::Map::new();
            for (_, view_name) in PRODUCT_VIEWS {
                let ids = client
                    .fetch_view_ids_only(id, view_name, primary_field)
                    .await
                    .with_context(|| format!("Fetching view {} of table {}", view_name, name))?;
                views.insert(view_name.to_string(), Value::from(ids));
            }
            let views_path = opts.out_dir.join(format!("{}.views.json", file_stem));
            write_json(&views_path, &views).await?;
        }

        println!("{} records", records.len());
    }

    println!(
        "\n✓ Backup complete: {} tables written to {}",
        tables.len(),
        opts.out_dir.display()
    );
    Ok(())
}

async fn write_json<T: serde::Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)
        .with_context(|| format!("Serializing {}", path.display()))?;
    tokio::fs::write(path, bytes)
        .await
        .with_context(|| format!("Writing {}", path.display()))
}

/// Turn a table name into a filesystem-safe stem. Letters (including accented
/// ones) and digits are kept; anything else becomes `_`. Falls back to
/// `<stem>-<table id>` if two tables sanitize to the same stem.
fn unique_file_stem(name: &str, id: &str, used: &mut HashSet<String>) -> String {
    let sanitized: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if sanitized.is_empty() {
        id.to_string()
    } else {
        sanitized
    };
    let stem = if used.contains(&stem) {
        format!("{}-{}", stem, id)
    } else {
        stem
    };
    used.insert(stem.clone());
    stem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_and_dedupes_names() {
        let mut used = HashSet::new();
        assert_eq!(
            unique_file_stem("Items de factures", "tbl1", &mut used),
            "Items_de_factures"
        );
        assert_eq!(
            unique_file_stem("Événements", "tbl2", &mut used),
            "Événements"
        );
        assert_eq!(
            unique_file_stem("Items/de factures", "tbl3", &mut used),
            "Items_de_factures-tbl3"
        );
        assert_eq!(unique_file_stem("  ", "tbl4", &mut used), "tbl4");
    }
}
