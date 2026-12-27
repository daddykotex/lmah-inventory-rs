use serde::Deserialize;
use sqlx::prelude::FromRow;

use crate::server::utils::validation::{required, required_date};

/// Database row structure for refunds table
#[derive(Debug, FromRow)]
pub struct RefundRow {
    pub id: i64,
    pub facture_id: i64, // Required FK to factures
    pub amount: i64,     // Amount in cents
    pub date: String,
    pub refund_type: String,
    pub cheque_number: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug)]
pub struct RefundInsert {
    pub facture_id: i64, // Required FK to factures
    pub amount: i64,     // Amount in cents
    pub date: String,
    pub refund_type: String,
    pub cheque_number: Option<String>,
}

#[derive(Debug)]
pub struct RefundView {
    pub id: i64,
    pub facture_id: i64, // Required FK to factures
    pub amount: i64,     // Amount in cents
    pub date: String,
    pub refund_type: String,
    pub cheque_number: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<RefundRow> for RefundView {
    fn from(value: RefundRow) -> Self {
        RefundView {
            id: value.id,
            facture_id: value.facture_id,
            amount: value.amount,
            date: value.date,
            refund_type: value.refund_type,
            cheque_number: value.cheque_number,
            created_at: value.created_at,
            updated_at: value.updated_at,
        }
    }
}

// Form structure for POST endpoints
#[derive(Deserialize, Debug)]
pub struct RefundForm {
    pub amount: String,
    pub date: String,
    #[serde(rename = "type")]
    pub refund_type: String,
    #[serde(rename = "cheque-number")]
    pub cheque_number: Option<String>,
}

impl RefundForm {
    /// Enforces the fields marked `required` in the transaction form
    /// (the amount is checked when it is parsed).
    pub fn validated(self) -> anyhow::Result<Self> {
        Ok(Self {
            date: required_date(&self.date, "Aucune date fournie ou la date est invalide")?,
            refund_type: required(&self.refund_type, "Le type de transaction est requis.")?,
            ..self
        })
    }
}
