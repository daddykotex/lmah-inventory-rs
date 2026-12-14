use anyhow::Result;
use clap::{Args, Parser, Subcommand};
use lmah_inventory_rs::cli::backup_airtable::{BackupAirtableOptions, run as backup_airtable_run};
use lmah_inventory_rs::cli::import_airtable_backup::{
    ImportAirtableBackupOptions, run as import_airtable_backup_run,
};
use lmah_inventory_rs::cli::migrate::{MigrateOptions, run as migrate_run};
use lmah_inventory_rs::cli::sync_site::{SyncSiteOptions, run as sync_site_run};
use std::path::PathBuf;

/// CLI tool for the LMAH inventory app
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
#[command(propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Load an Airtable backup (from backup-airtable) into the SQLite database
    ImportAirtableBackup(ImportAirtableBackupArgs),
    /// Back up every Airtable table to JSON (one schema file + one data file per table)
    BackupAirtable(BackupAirtableArgs),
    /// Export product data as JSON for the marieealhonneur Hugo site
    SyncSite(SyncSiteArgs),
    /// Apply the database migrations embedded in this binary
    Migrate(MigrateArgs),
}

#[derive(Args, Debug)]
struct MigrateArgs {
    /// Location of the SQLite database (e.g. sqlite://data/lmah.db)
    #[arg(long, env = "DATABASE_URL")]
    db_url: String,

    /// Create the database file if it does not exist
    #[arg(long)]
    create: bool,

    /// List migrations and their status without applying anything
    #[arg(long)]
    dry_run: bool,
}

#[derive(Args, Debug)]
struct ImportAirtableBackupArgs {
    /// Location of the SQLite database
    #[arg(short, long, env = "DATABASE_URL")]
    target: String,

    /// Directory written by backup-airtable (contains <Table>.data.json files)
    #[arg(long)]
    from: PathBuf,

    /// GCS public bucket used to rewrite product image URLs
    #[arg(long, env = "LMAH_GOOGLE_PUBLIC_BUCKET_NAME")]
    public_bucket: Option<String>,
}

#[derive(Args, Debug)]
struct BackupAirtableArgs {
    /// Airtable personal access token (needs data.records:read and schema.bases:read)
    #[arg(long, env = "LMAH_AIRTABLE_PAT", hide_env_values = true)]
    airtable_pat: String,

    /// Airtable base URL (e.g. https://api.airtable.com/v0/appXXXXX/)
    #[arg(long, env = "LMAH_AIRTABLE_URL")]
    airtable_url: String,

    /// Directory where the backup files will be written
    #[arg(short, long)]
    out: PathBuf,
}

#[derive(Args, Debug)]
struct SyncSiteArgs {
    /// Location of the SQLite database
    #[arg(long, env = "DATABASE_URL")]
    db_url: String,

    /// Directory where the JSON files will be written
    #[arg(short, long)]
    out: PathBuf,
}

async fn import_airtable_backup(args: &ImportAirtableBackupArgs) -> Result<()> {
    import_airtable_backup_run(ImportAirtableBackupOptions {
        target: args.target.clone(),
        backup_dir: args.from.clone(),
        public_bucket: args.public_bucket.clone(),
    })
    .await
}

async fn backup_airtable(args: &BackupAirtableArgs) -> Result<()> {
    backup_airtable_run(BackupAirtableOptions {
        airtable_pat: args.airtable_pat.clone(),
        airtable_url: args.airtable_url.clone(),
        out_dir: args.out.clone(),
    })
    .await
}

async fn sync_site(args: &SyncSiteArgs) -> Result<()> {
    sync_site_run(SyncSiteOptions {
        db_url: &args.db_url,
        out_dir: &args.out,
    })
    .await
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match &cli.command {
        Commands::ImportAirtableBackup(args) => import_airtable_backup(args).await?,
        Commands::BackupAirtable(args) => backup_airtable(args).await?,
        Commands::SyncSite(args) => sync_site(args).await?,
        Commands::Migrate(args) => {
            migrate_run(MigrateOptions {
                db_url: &args.db_url,
                create: args.create,
                dry_run: args.dry_run,
            })
            .await?
        }
    }

    Ok(())
}
