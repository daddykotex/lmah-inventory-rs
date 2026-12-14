use anyhow::{Context, Result};
use reqwest::Client;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::cli::migration::AirtableRecords;

/// Thin wrapper over `reqwest::Client` for Airtable REST API calls.
///
/// Handles bearer-token auth and offset-based pagination. Table names are
/// appended to `base_url` and URL-encoded (names contain spaces and accents,
/// e.g. `Items de factures`, `Événements`).
#[derive(Debug, Clone)]
pub struct AirtableClient {
    http: Client,
    base_url: String,
    pat: String,
}

#[derive(Debug, Deserialize)]
struct Page {
    #[serde(default)]
    records: Vec<Value>,
    #[serde(default)]
    offset: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TablesResponse {
    tables: Vec<Value>,
}

const MAX_RATE_LIMIT_RETRIES: u32 = 3;
const RATE_LIMIT_BACKOFF: std::time::Duration = std::time::Duration::from_secs(30);

impl AirtableClient {
    pub fn new(base_url: String, pat: String) -> Self {
        let base_url = if base_url.ends_with('/') {
            base_url
        } else {
            format!("{}/", base_url)
        };
        Self {
            http: Client::new(),
            base_url,
            pat,
        }
    }

    /// GET `url` with bearer auth and decode the JSON body. Retries on
    /// HTTP 429 (Airtable rate limit: 5 req/s per base, 30s penalty).
    async fn get_json<R: DeserializeOwned>(
        &self,
        url: &str,
        query: &[(&str, String)],
    ) -> Result<R> {
        let mut attempt = 0;
        loop {
            let resp = self
                .http
                .get(url)
                .bearer_auth(&self.pat)
                .query(query)
                .send()
                .await
                .with_context(|| format!("GET {} failed", url))?;

            let status = resp.status();
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt < MAX_RATE_LIMIT_RETRIES
            {
                attempt += 1;
                eprintln!(
                    "Airtable rate limit hit on {}, waiting {}s (retry {}/{})",
                    url,
                    RATE_LIMIT_BACKOFF.as_secs(),
                    attempt,
                    MAX_RATE_LIMIT_RETRIES
                );
                tokio::time::sleep(RATE_LIMIT_BACKOFF).await;
                continue;
            }
            if !status.is_success() {
                let body = resp.text().await.unwrap_or_default();
                anyhow::bail!("GET {} returned {}: {}", url, status, body);
            }

            return resp
                .json()
                .await
                .with_context(|| format!("Decoding JSON response from {}", url));
        }
    }

    /// Split `base_url` (e.g. `https://api.airtable.com/v0/appXXX/`) into the
    /// API root (`https://api.airtable.com/v0`) and the base id (`appXXX`).
    fn api_root_and_base_id(&self) -> Result<(&str, &str)> {
        let trimmed = self.base_url.trim_end_matches('/');
        trimmed
            .rsplit_once('/')
            .filter(|(_, base)| base.starts_with("app"))
            .with_context(|| {
                format!(
                    "Cannot extract base id from Airtable URL {} (expected .../v0/appXXXX/)",
                    self.base_url
                )
            })
    }

    /// List every table of the base via the Metadata API, returning the raw
    /// table objects (id, name, primaryFieldId, fields, views, ...).
    ///
    /// Requires the PAT to have the `schema.bases:read` scope.
    pub async fn list_tables(&self) -> Result<Vec<Value>> {
        let (root, base_id) = self.api_root_and_base_id()?;
        let url = format!("{}/meta/bases/{}/tables", root, base_id);
        let resp: TablesResponse = self
            .get_json(&url, &[])
            .await
            .context("Listing Airtable tables (does the PAT have the schema.bases:read scope?)")?;
        Ok(resp.tables)
    }

    fn table_url(&self, table: &str) -> String {
        format!("{}{}", self.base_url, urlencode(table))
    }

    async fn fetch_pages(&self, table: &str, view: Option<&str>) -> Result<Vec<Value>> {
        self.fetch_pages_with(table, view, None).await
    }

    /// Like [`Self::fetch_pages`], optionally restricting the returned fields
    /// to a single field id (keeps payloads small when only ids are needed).
    async fn fetch_pages_with(
        &self,
        table: &str,
        view: Option<&str>,
        only_field: Option<&str>,
    ) -> Result<Vec<Value>> {
        let url = self.table_url(table);
        let mut all: Vec<Value> = Vec::new();
        let mut offset: Option<String> = None;

        loop {
            let mut query: Vec<(&str, String)> = Vec::new();
            query.push(("pageSize", "100".to_string()));
            if let Some(v) = view {
                query.push(("view", v.to_string()));
            }
            if let Some(f) = only_field {
                query.push(("fields[]", f.to_string()));
                query.push(("returnFieldsByFieldId", "true".to_string()));
            }
            if let Some(o) = &offset {
                query.push(("offset", o.clone()));
            }

            let page: Page = self
                .get_json(&url, &query)
                .await
                .with_context(|| format!("Fetching Airtable table {}", table))?;

            all.extend(page.records);

            match page.offset {
                Some(next) => offset = Some(next),
                None => break,
            }
        }

        Ok(all)
    }

    /// Fetch every record in `table`, decoding each `fields` object into `T`.
    pub async fn fetch_all<T>(&self, table: &str) -> Result<AirtableRecords<T>>
    where
        T: DeserializeOwned,
    {
        let records = self.fetch_pages(table, None).await?;
        let typed: AirtableRecords<T> = serde_json::from_value(serde_json::json!({
            "records": records,
        }))
        .with_context(|| format!("Decoding records for table {}", table))?;
        Ok(typed)
    }

    /// Fetch every record in `table` as raw JSON values, preserving all fields.
    /// Used when we need to mutate fields before decoding (product URL rewrite,
    /// facture_item `_itemType` injection).
    pub async fn fetch_all_raw(&self, table: &str) -> Result<Vec<Value>> {
        self.fetch_pages(table, None).await
    }

    /// Fetch record ids from a specific view, preserving the view's sort order.
    pub async fn fetch_view_ids(&self, table: &str, view: &str) -> Result<Vec<String>> {
        self.fetch_view_ids_only(table, view, None).await
    }

    /// Like [`Self::fetch_view_ids`], but asks Airtable to return only
    /// `only_field` (a field id, e.g. the primary field) for each record.
    pub async fn fetch_view_ids_only(
        &self,
        table: &str,
        view: &str,
        only_field: Option<&str>,
    ) -> Result<Vec<String>> {
        let records = self.fetch_pages_with(table, Some(view), only_field).await?;
        let mut ids = Vec::with_capacity(records.len());
        for r in records {
            let id = r
                .get("id")
                .and_then(|v| v.as_str())
                .with_context(|| format!("Record in view {} missing id", view))?
                .to_string();
            ids.push(id);
        }
        Ok(ids)
    }
}

fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        let unreserved =
            b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'~';
        if unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}
