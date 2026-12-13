use anyhow::{Context, Result};
use std::path::Path;

use crate::server::services::site_export::{OUTPUTS, render_site_json};

pub struct SyncSiteOptions<'a> {
    pub db_url: &'a str,
    pub out_dir: &'a Path,
}

pub async fn run(opts: SyncSiteOptions<'_>) -> Result<()> {
    if !opts.out_dir.exists() {
        anyhow::bail!(
            "Output directory does not exist: {}",
            opts.out_dir.display()
        );
    }

    println!("LMAH Inventory - Site Sync");
    println!("==========================");
    println!("Database: {}", opts.db_url);
    println!("Output:   {}", opts.out_dir.display());
    println!();

    let pool = crate::server::database::connect_to_url(&opts.db_url.to_string()).await?;

    for (order_table, file_stem) in OUTPUTS {
        println!("→ {} → {}.json", order_table, file_stem);
        let render = render_site_json(&pool, file_stem)
            .await?
            .with_context(|| format!("Unknown site output: {}", file_stem))?;
        for msg in &render.skipped {
            eprintln!("  {}", msg);
        }
        let path = opts.out_dir.join(format!("{}.json", file_stem));
        std::fs::write(&path, &render.json)
            .with_context(|| format!("Failed to write {}", path.display()))?;
        println!("  wrote {} entries", render.entry_count);
    }

    Ok(())
}
