use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use lmah_inventory_rs::server::{database::connect_to_url_with, routes::bootstrap::build_router};
use sqlx::SqlitePool;
use tokio::net::TcpListener;
use url::Url;

use crate::fixtures::make_state_with_test_mode;

/// The checked-in vanilla database: products and config only, no customer data.
const VANILLA_DB: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/test.db");
const STATIC_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/static");

/// A running instance of the full application, backed by a private copy of
/// the vanilla database. Each test gets its own; dropping it stops the server
/// and deletes the database copy.
pub struct TestApp {
    pub base: Url,
    pub pool: SqlitePool,
    dir: PathBuf,
    server: tokio::task::JoinHandle<()>,
}

impl TestApp {
    pub async fn spawn() -> Result<Self> {
        let dir = unique_temp_dir("lmah-e2e")?;
        let db_path = dir.join("test.db");
        std::fs::copy(VANILLA_DB, &db_path).context("copying vanilla test.db")?;

        let pool = connect_to_url_with(&format!("sqlite://{}", db_path.display()), false).await?;
        // The fixture may predate newer migrations: bring it up to date.
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .context("migrating test db")?;

        let state = make_state_with_test_mode(pool.clone(), true).await;
        let router = build_router(state, STATIC_DIR.to_string());

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                eprintln!("test server stopped: {e}");
            }
        });

        Ok(Self {
            base: Url::parse(&format!("http://{addr}"))?,
            pool,
            dir,
            server,
        })
    }
}

impl TestApp {
    /// Insert a client directly, for scenarios that start from an existing one.
    pub async fn seed_client(&self, first: &str, last: &str, phone: &str) -> Result<i64> {
        let id = sqlx::query_scalar(
            "INSERT INTO clients (first_name, last_name, phone1) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(first)
        .bind(last)
        .bind(phone)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Insert an event directly. `date` is `YYYY-MM-DD`.
    pub async fn seed_event(&self, name: &str, event_type: &str, date: &str) -> Result<i64> {
        let id = sqlx::query_scalar(
            "INSERT INTO events (name, event_type, date) VALUES (?, ?, ?) RETURNING id",
        )
        .bind(name)
        .bind(event_type)
        .bind(date)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.server.abort();
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            eprintln!("could not remove {}: {e}", self.dir.display());
        }
    }
}

/// A fresh directory under the system temp dir. The counter matters: tests
/// run in parallel and the clock alone (microseconds on macOS) can collide,
/// letting one test delete another's database.
pub fn unique_temp_dir(prefix: &str) -> Result<PathBuf> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}
