use axum::Router;
use clap::Parser;
use lmah_inventory_rs::server::{
    database::connect_to_url,
    routes::{GoogleConfig, PdfRocketConfig, RouterConfig, WebConfig, bootstrap::setup_routes},
};
use tokio::net::TcpListener;

/// Options for starting the server
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
pub struct ServerConfig {
    /// Location of the SQLite database
    #[arg(short, long, env = "DATABASE_URL")]
    db_url: String,

    /// Port of the HTTP server
    #[arg(short, long, default_value = "3000")]
    port: u16,

    /// Key used to encrypt/decrypt cookies
    #[arg(long, env = "LMAH_COOKIE_KEY")]
    lmah_cookie_key: String,

    /// OAuth key for Google OAuth2 flow
    #[arg(long, env = "LMAH_GOOGLE_OAUTH_KEY")]
    lmah_google_oauth_key: String,

    /// OAuth secret for Google OAuth2 flow
    #[arg(long, env = "LMAH_GOOGLE_OAUTH_SECRET")]
    lmah_google_oauth_secret: String,

    /// Google service account key as json, alternatively
    /// this application can use GOOGLE_APPLICATION_CREDENTIALS
    #[arg(long, env = "LMAH_GOOGLE_CREDENTIALS", hide_env_values = true)]
    lmah_google_credentials: Option<String>,

    /// GCP Storage bucket for internal files (PDFs, etc.)
    #[arg(long, env = "LMAH_GOOGLE_INTERNAL_FILES_BUCKET_NAME")]
    lmah_google_internal_files_bucket_name: String,

    /// GCP Storage bucket for publicly-served files (product images)
    #[arg(long, env = "LMAH_GOOGLE_PUBLIC_BUCKET_NAME")]
    lmah_google_public_bucket_name: String,

    /// OAuth secret for Google OAuth2 flow
    #[arg(long, env = "LMAH_EXTERNAL_URL")]
    lmah_external_url: String,

    /// PDF Rocket API key
    #[arg(long, env = "LMAH_PDF_ROCKET_API_KEY")]
    lmah_pdf_rocket_api_key: String,

    /// Authorized users: email1@test.com,email2@test.com
    #[arg(long, env = "LMAH_AUTHORIZED_USERS")]
    lmah_authorized_users: String,

    /// Enable test mode: bypasses Google OAuth so `/signin/complete?state=dummy&code=dummy`
    /// mints a session directly. Must NEVER be enabled in production.
    #[arg(long, env = "TEST_MODE", default_value_t = false)]
    test_mode: bool,

    /// Bearer secret for the `/api/site/*` JSON endpoints (required, non-empty).
    #[arg(
        long,
        env = "LMAH_SITE_API_SECRET",
        hide_env_values = true,
        value_parser = clap::builder::NonEmptyStringValueParser::new()
    )]
    lmah_site_api_secret: String,

    /// Directory served under `/static`
    #[arg(long, env = "LMAH_STATIC_DIR", default_value = "static")]
    lmah_static_dir: String,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .expect("Failed to install rustls crypto provider");

    let config = ServerConfig::parse();

    let pool = connect_to_url(&config.db_url).await?;

    let authorized_users: Vec<String> = config
        .lmah_authorized_users
        .split(",")
        .map(String::from)
        .collect();

    if config.test_mode {
        eprintln!(
            "WARNING: TEST_MODE is enabled — Google OAuth is bypassed. Do not use in production."
        );
    }

    let web_config = WebConfig::new(
        config.lmah_external_url,
        config.lmah_cookie_key,
        authorized_users,
        config.test_mode,
    );

    let google_config = GoogleConfig::new(
        config.lmah_google_oauth_key,
        config.lmah_google_oauth_secret,
        config.lmah_google_credentials,
        config.lmah_google_internal_files_bucket_name,
        config.lmah_google_public_bucket_name,
    );

    let pdf_rocket_config = PdfRocketConfig::new(config.lmah_pdf_rocket_api_key);

    let router_config = RouterConfig::new(
        web_config,
        google_config,
        pdf_rocket_config,
        config.lmah_site_api_secret,
    );
    let app: Router = setup_routes(pool, router_config, config.lmah_static_dir).await;

    let mut listenfd = listenfd::ListenFd::from_env();
    match listenfd.take_tcp_listener(0)? {
        Some(_listener) => {
            _listener.set_nonblocking(true)?;
            let listener = TcpListener::from_std(_listener)?;
            axum::serve(listener, app).await?;
        }
        None => {
            let listener =
                tokio::net::TcpListener::bind(format!("0.0.0.0:{}", config.port)).await?;
            axum::serve(listener, app).await?;
        }
    };
    Ok(())
}
