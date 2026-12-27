use std::fmt;

/// A user-facing validation error (e.g. a payment amount that is too high).
///
/// Services return it wrapped in an `anyhow::Error`. The HTTP layer detects it
/// and redirects back to the page the form came from, with the message in the
/// `errorMsg` query parameter, which the navbar displays as a red alert.
/// The message is shown to the user as-is, so it should be in French.
#[derive(Debug)]
pub struct ValidationError(pub String);

impl ValidationError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ValidationError {}

/// Builds an `anyhow::Error` holding a [`ValidationError`].
/// Bail out of a service with `return Err(invalid("..."))`.
pub fn invalid(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(ValidationError::new(message))
}

/// Same as [`invalid`], for use in `map_err`: logs the underlying cause, which is
/// not shown to the user.
pub fn invalid_because(message: impl Into<String>, cause: impl fmt::Display) -> anyhow::Error {
    let message = message.into();
    eprintln!("Validation error \"{}\" caused by: {}", message, cause);
    invalid(message)
}

/// Backend counterpart of a `required` input: rejects a blank value with
/// `message`, otherwise returns it trimmed.
pub fn required(value: &str, message: &str) -> anyhow::Result<String> {
    let value = value.trim();
    if value.is_empty() {
        Err(invalid(message))
    } else {
        Ok(value.to_string())
    }
}

/// Same as [`required`], for a field the browser may not send at all.
pub fn required_opt(value: Option<&str>, message: &str) -> anyhow::Result<String> {
    required(value.unwrap_or_default(), message)
}

/// Backend counterpart of a `required` date picker: rejects a blank or
/// malformed date with `message`, otherwise returns it trimmed.
pub fn required_date(value: &str, message: &str) -> anyhow::Result<String> {
    let value = required(value, message)?;
    if is_valid_date(&value) {
        Ok(value)
    } else {
        Err(invalid(message))
    }
}

/// Parses a `YYYY-MM-DD` date, as produced by the date pickers.
pub fn is_valid_date(s: &str) -> bool {
    let mut parts = s.trim().splitn(3, '-');
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i32>(), m.parse::<u8>(), d.parse::<u8>()) else {
        return false;
    };
    let Ok(month) = time::Month::try_from(m) else {
        return false;
    };
    time::Date::from_calendar_date(y, month, d).is_ok()
}

#[test]
fn test_is_valid_date() {
    assert!(is_valid_date("2026-12-14"));
    assert!(is_valid_date("2024-02-29"));
    assert!(!is_valid_date("2025-02-29"));
    assert!(!is_valid_date("2026-13-01"));
    assert!(!is_valid_date(""));
    assert!(!is_valid_date("hello"));
}
