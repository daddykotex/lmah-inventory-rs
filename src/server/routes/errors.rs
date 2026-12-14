/// Grabbed from:
/// https://github.com/tokio-rs/axum/blob/main/examples/anyhow-error-response/src/main.rs
use axum::{
    http::StatusCode,
    response::{IntoResponse, Redirect, Response},
};

use crate::server::utils::validation::ValidationError;

pub enum AppError {
    /// Unexpected failure: rendered as a 500.
    Internal(anyhow::Error),
    /// User-facing validation failure: redirects to `redirect_to` with `?errorMsg=<message>`,
    /// which the navbar displays as a red alert (same behaviour as the Scala version).
    Validation {
        message: String,
        redirect_to: String,
    },
}

impl AppError {
    /// Builds the URL to redirect to, with the message in the `errorMsg` query parameter.
    fn error_redirect_url(redirect_to: &str, message: &str) -> String {
        let separator = if redirect_to.contains('?') { '&' } else { '?' };
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("errorMsg", message)
            .finish();
        format!("{}{}{}", redirect_to, separator, query)
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match self {
            AppError::Internal(err) => {
                // A validation error that no handler attached a redirect to: still show
                // its (user-facing) message, but as a 400 rather than a 500.
                if let Some(validation) = err.downcast_ref::<ValidationError>() {
                    eprintln!(
                        "Returning validation error without redirect: {}",
                        validation
                    );
                    return (StatusCode::BAD_REQUEST, validation.to_string()).into_response();
                }
                eprintln!("Returning error at the HTTP layer: {:?}", err);
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Something went wrong: {}", err),
                )
                    .into_response()
            }
            AppError::Validation {
                message,
                redirect_to,
            } => {
                eprintln!(
                    "Validation error, redirecting to {}: {}",
                    redirect_to, message
                );
                Redirect::to(&Self::error_redirect_url(&redirect_to, &message)).into_response()
            }
        }
    }
}

impl<E> From<E> for AppError
where
    E: Into<anyhow::Error>,
{
    fn from(err: E) -> Self {
        Self::Internal(err.into())
    }
}

pub trait RedirectOnValidation<T> {
    /// If the error is a [`ValidationError`], redirect to `url` with the message in `errorMsg`.
    /// Any other error stays an internal error.
    fn redirect_on_validation(self, url: impl Into<String>) -> Result<T, AppError>;
}

impl<T> RedirectOnValidation<T> for anyhow::Result<T> {
    fn redirect_on_validation(self, url: impl Into<String>) -> Result<T, AppError> {
        self.map_err(|err| match err.downcast_ref::<ValidationError>() {
            Some(validation) => AppError::Validation {
                message: validation.0.clone(),
                redirect_to: url.into(),
            },
            None => AppError::Internal(err),
        })
    }
}

#[test]
fn test_error_redirect_url() {
    assert_eq!(
        AppError::error_redirect_url(
            "/factures/1/transactions",
            "Le montant du paiement est trop élevé."
        ),
        "/factures/1/transactions?errorMsg=Le+montant+du+paiement+est+trop+%C3%A9lev%C3%A9."
    );
    assert_eq!(
        AppError::error_redirect_url("/a?x=1", "b"),
        "/a?x=1&errorMsg=b"
    );
}
