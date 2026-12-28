use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use chromiumoxide::cdp::browser_protocol::page::CaptureScreenshotFormat;
use chromiumoxide::cdp::js_protocol::runtime::{
    ConsoleApiCalledType, EventConsoleApiCalled, EventExceptionThrown,
};
use chromiumoxide::page::ScreenshotParams;
use chromiumoxide::{Browser, BrowserConfig, Page};
use futures_util::StreamExt;
use url::Url;

use super::app::unique_temp_dir;

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(50);

/// A headless Chrome tab pointed at a [`super::app::TestApp`], with a small
/// vocabulary of user actions. JS exceptions and `console.error` calls are
/// recorded for the whole session; check them with [`Ui::assert_no_js_errors`].
pub struct Ui {
    pub page: Page,
    base: Url,
    js_errors: Arc<Mutex<Vec<String>>>,
    _browser: Browser,
    _handler: tokio::task::JoinHandle<()>,
    _listeners: Vec<tokio::task::JoinHandle<()>>,
    profile_dir: PathBuf,
}

impl Ui {
    /// Launch Chrome and log in through the TEST_MODE dummy OAuth flow.
    pub async fn login(base: &Url) -> Result<Self> {
        let profile_dir = unique_temp_dir("lmah-e2e-chrome")?;
        let mut config = BrowserConfig::builder()
            .user_data_dir(&profile_dir)
            .window_size(1280, 1024)
            // Use the window size instead of chromiumoxide's 800x600 default.
            .viewport(None);
        if std::env::var_os("E2E_HEADFUL").is_some() {
            config = config.with_head();
        }
        let config = config
            .build()
            .map_err(|e| anyhow::anyhow!("browser config: {e}"))?;
        let (browser, mut handler) = Browser::launch(config)
            .await
            .context("launching chrome — is it installed?")?;
        let handler = tokio::spawn(async move { while handler.next().await.is_some() {} });

        let page = browser.new_page("about:blank").await?;
        let js_errors = Arc::new(Mutex::new(Vec::new()));

        let mut exceptions = page.event_listener::<EventExceptionThrown>().await?;
        let errs = js_errors.clone();
        let t_exc = tokio::spawn(async move {
            while let Some(ev) = exceptions.next().await {
                let d = &ev.exception_details;
                let desc = d
                    .exception
                    .as_ref()
                    .and_then(|e| e.description.clone())
                    .unwrap_or_default();
                if let Ok(mut g) = errs.lock() {
                    g.push(format!("[exception] {} {desc}", d.text));
                }
            }
        });

        let mut console = page.event_listener::<EventConsoleApiCalled>().await?;
        let errs = js_errors.clone();
        let t_con = tokio::spawn(async move {
            while let Some(ev) = console.next().await {
                if !matches!(ev.r#type, ConsoleApiCalledType::Error) {
                    continue;
                }
                let text = ev
                    .args
                    .iter()
                    .filter_map(|a| a.value.as_ref().map(|v| v.to_string()))
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Ok(mut g) = errs.lock() {
                    g.push(format!("[console.error] {text}"));
                }
            }
        });

        let ui = Self {
            page,
            base: base.clone(),
            js_errors,
            _browser: browser,
            _handler: handler,
            _listeners: vec![t_exc, t_con],
            profile_dir,
        };
        ui.goto("/signin/complete?state=dummy&code=dummy").await?;
        anyhow::ensure!(
            ui.path().await?.starts_with("/factures"),
            "login did not land on /factures (at {})",
            ui.path().await?
        );
        Ok(ui)
    }

    pub async fn goto(&self, path: &str) -> Result<()> {
        let url = self.base.join(path)?;
        self.page.goto(url.as_str()).await?;
        self.wait_ready().await
    }

    /// Current path plus query string, e.g. `/clients/1?success=true`.
    pub async fn path(&self) -> Result<String> {
        let raw = self.page.url().await?.unwrap_or_default();
        let url = Url::parse(&raw)?;
        Ok(match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        })
    }

    pub async fn click(&self, selector: &str) -> Result<()> {
        self.find(selector).await?.click().await?;
        Ok(())
    }

    /// Click something that navigates (a link, a submit button) and wait for
    /// the next page to finish loading.
    pub async fn click_and_wait(&self, selector: &str) -> Result<()> {
        let before = self.page.url().await?;
        self.click(selector).await?;
        let start = Instant::now();
        while self.page.url().await? == before {
            if start.elapsed() > TIMEOUT {
                bail!("clicking {selector:?} did not navigate away from {before:?}");
            }
            tokio::time::sleep(POLL).await;
        }
        self.wait_ready().await
    }

    /// Focus a field and type into it with real key events (so input masks
    /// and validation handlers run as they would for a user).
    pub async fn fill(&self, selector: &str, text: &str) -> Result<()> {
        let el = self.find(selector).await?;
        el.click().await?;
        el.type_str(text).await?;
        Ok(())
    }

    pub async fn value(&self, selector: &str) -> Result<String> {
        let js = format!(
            "document.querySelector({})?.value ?? null",
            serde_json::to_string(selector)?
        );
        let v: Option<String> = self.page.evaluate(js).await?.into_value()?;
        v.with_context(|| format!("no element matches {selector:?}"))
    }

    pub async fn text(&self, selector: &str) -> Result<String> {
        Ok(self
            .find(selector)
            .await?
            .inner_text()
            .await?
            .unwrap_or_default())
    }

    /// Wait for an element to appear, then return it.
    pub async fn find(&self, selector: &str) -> Result<chromiumoxide::Element> {
        let start = Instant::now();
        loop {
            match self.page.find_element(selector).await {
                Ok(el) => return Ok(el),
                Err(_) if start.elapsed() < TIMEOUT => tokio::time::sleep(POLL).await,
                Err(e) => return Err(e).with_context(|| format!("waiting for {selector:?}")),
            }
        }
    }

    pub async fn assert_no_js_errors(&self) -> Result<()> {
        let errs = self
            .js_errors
            .lock()
            .map_err(|_poisoned| anyhow::anyhow!("js error mutex poisoned"))?;
        if !errs.is_empty() {
            bail!("JS errors during the scenario:\n  {}", errs.join("\n  "));
        }
        Ok(())
    }

    /// Save a full-page screenshot under `target/e2e-screenshots/<name>.png`.
    pub async fn screenshot(&self, name: &str) -> Result<PathBuf> {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/e2e-screenshots");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{name}.png"));
        let params = ScreenshotParams::builder()
            .format(CaptureScreenshotFormat::Png)
            .full_page(true)
            .build();
        self.page.save_screenshot(params, &path).await?;
        Ok(path)
    }

    /// Run a scenario body; on failure, save a screenshot named after the
    /// scenario and include the current URL in the error.
    pub async fn scenario<F>(&self, name: &str, body: F) -> Result<()>
    where
        F: std::future::Future<Output = Result<()>>,
    {
        let result = body.await;
        if let Err(e) = result {
            let at = self.path().await.unwrap_or_default();
            let shot = match self.screenshot(name).await {
                Ok(p) => p.display().to_string(),
                Err(se) => format!("<screenshot failed: {se}>"),
            };
            bail!("{e:#}\n  at: {at}\n  screenshot: {shot}");
        }
        self.assert_no_js_errors().await
    }

    async fn wait_ready(&self) -> Result<()> {
        let start = Instant::now();
        loop {
            let state: String = self
                .page
                .evaluate("document.readyState")
                .await?
                .into_value()?;
            if state == "complete" {
                return Ok(());
            }
            if start.elapsed() > TIMEOUT {
                bail!("page never finished loading (readyState={state})");
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        // Best effort: Chrome may still hold files for a moment.
        let _ignored = std::fs::remove_dir_all(&self.profile_dir);
    }
}
