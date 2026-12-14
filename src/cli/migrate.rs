use anyhow::{Context, Result};
use sqlx::migrate::Migrator;
use std::collections::HashSet;

/// Migrations embedded into the binary at compile time (see `build.rs` for rebuild triggers).
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

pub struct MigrateOptions<'a> {
    pub db_url: &'a str,
    /// Create the database file if it does not exist.
    pub create: bool,
    /// Only list migrations and whether they are applied; change nothing.
    pub dry_run: bool,
}

pub async fn run(opts: MigrateOptions<'_>) -> Result<()> {
    println!("LMAH Inventory - Database migrations");
    println!("====================================");

    let pool = crate::server::database::connect_to_url_with(opts.db_url, opts.create)
        .await
        .with_context(|| {
            if opts.create {
                format!("Could not open database {}", opts.db_url)
            } else {
                format!(
                    "Could not open database {} (pass --create to create it)",
                    opts.db_url
                )
            }
        })?;

    let applied: HashSet<i64> = applied_versions(&pool).await?;

    println!();
    for m in MIGRATOR.iter() {
        let status = if applied.contains(&m.version) {
            "applied"
        } else {
            "pending"
        };
        println!("  [{status:>7}] {} {}", m.version, m.description);
    }
    println!();

    let pending = MIGRATOR
        .iter()
        .filter(|m| !applied.contains(&m.version))
        .count();

    if opts.dry_run {
        println!("Dry run: {pending} pending migration(s), nothing applied.");
        return Ok(());
    }

    if pending == 0 {
        println!("Database is up to date.");
    } else {
        MIGRATOR
            .run(&pool)
            .await
            .context("Failed to apply migrations")?;
        println!("Applied {pending} migration(s).");
    }

    pool.close().await;
    Ok(())
}

/// Versions recorded in sqlx's `_sqlx_migrations` table (empty if it doesn't exist yet).
async fn applied_versions(pool: &sqlx::SqlitePool) -> Result<HashSet<i64>> {
    let table_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = '_sqlx_migrations')",
    )
    .fetch_one(pool)
    .await?;

    if !table_exists {
        return Ok(HashSet::new());
    }

    let versions: Vec<i64> =
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success = 1")
            .fetch_all(pool)
            .await?;
    Ok(versions.into_iter().collect())
}
