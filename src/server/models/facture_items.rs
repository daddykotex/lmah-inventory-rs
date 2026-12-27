use serde::Deserialize;
use sqlx::prelude::FromRow;

use crate::server::utils::validation::required_opt;

/// Database row structure for facture_items table
/// This is a polymorphic table with type-specific fields
#[derive(Debug, FromRow)]
pub struct FactureItemRow {
    pub id: i64,
    pub facture_id: i64,   // Required FK to factures
    pub product_id: i64,   // Required FK to products
    pub item_type: String, // "Produit", "Location", or "Alteration"

    // Common fields (all types)
    pub price: Option<i64>, // in cents
    pub notes: Option<String>,
    pub quantity: i64, // Default 1

    // Produit-specific fields
    pub extra_large_size: Option<i64>, // in cents
    pub rebate_percent: Option<i64>,
    pub size: Option<String>,
    pub chest: Option<i64>,
    pub waist: Option<i64>,
    pub hips: Option<i64>,
    pub color: Option<String>,
    pub beneficiary: Option<String>,
    pub floor_item: bool, // Default false

    // Location-specific fields
    pub insurance: Option<i64>,   // in cents
    pub other_costs: Option<i64>, // in cents

    // Alteration-specific fields
    pub rebate_dollar: Option<i64>, // in cents

    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug)]
pub struct FactureItemInsert {
    pub facture_id: i64,   // Required FK to factures
    pub product_id: i64,   // Required FK to products
    pub item_type: String, // "Produit", "Location", or "Alteration"

    // Common fields (all types)
    pub price: Option<i64>, // in cents
    pub notes: Option<String>,
    pub quantity: i64, // Default 1

    // Produit-specific fields
    pub extra_large_size: Option<i64>, // in cents
    pub rebate_percent: Option<i64>,
    pub size: Option<String>,
    pub chest: Option<i64>,
    pub waist: Option<i64>,
    pub hips: Option<i64>,
    pub color: Option<String>,
    pub beneficiary: Option<String>,
    pub floor_item: bool, // Default false

    // Location-specific fields
    pub insurance: Option<i64>,   // in cents
    pub other_costs: Option<i64>, // in cents

    // Alteration-specific fields
    pub rebate_dollar: Option<i64>, // in cents
}

pub struct FactureItemProduct {
    pub price: Option<i64>, // in cents
    pub notes: Option<String>,
    pub quantity: i64, // Default 1
    //
    pub extra_large_size: Option<i64>, // in cents
    pub rebate_percent: Option<i64>,
    pub size: Option<String>,
    pub chest: Option<i64>,
    pub waist: Option<i64>,
    pub hips: Option<i64>,
    pub color: Option<String>,
    pub beneficiary: Option<String>,
    pub floor_item: bool, // Default false
}

impl FactureItemProduct {
    pub fn rebate_percent_applied(&self) -> Option<i64> {
        self.price
            .zip(self.rebate_percent)
            .filter(|(_, r)| *r > 0)
            .map(|(price, rebate_percent)| {
                ((self.quantity as f64) * ((rebate_percent as f64) / 100.0 * (price as f64)))
                    .round() as i64
            })
    }
}
pub struct FactureItemLocation {
    pub price: Option<i64>, // in cents
    pub notes: Option<String>,
    pub quantity: i64, // Default 1
    //
    pub beneficiary: Option<String>,
    pub insurance: Option<i64>,   // in cents
    pub other_costs: Option<i64>, // in cents
}
pub struct FactureItemAlteration {
    pub price: Option<i64>, // in cents
    pub notes: Option<String>,
    pub quantity: i64, // Default 1
    //
    pub rebate_dollar: Option<i64>, // in cents
}

pub enum FactureItemValue<Location, Alteration, Product> {
    FactureItemProduct(Product),
    FactureItemLocation(Location),
    FactureItemAlteration(Alteration),
}

pub type FactureItemType =
    FactureItemValue<FactureItemLocation, FactureItemAlteration, FactureItemProduct>;
pub struct FactureItemView {
    pub id: i64,
    pub facture_id: i64, // Required FK to factures
    pub product_id: i64, // Required FK to products
    pub created_at: String,
    pub updated_at: String,
    pub value: FactureItemType,
}

impl FactureItemView {
    pub fn blank(
        product_name: &str,
        product_price: Option<i64>,
    ) -> FactureItemValue<FactureItemLocation, FactureItemAlteration, FactureItemProduct> {
        match product_name {
            "Altération" => FactureItemValue::FactureItemAlteration(FactureItemAlteration {
                price: product_price,
                notes: None,
                quantity: 1,
                rebate_dollar: None,
            }),
            "Location" => FactureItemValue::FactureItemLocation(FactureItemLocation {
                price: product_price,
                notes: None,
                quantity: 1,
                beneficiary: None,
                insurance: None,
                other_costs: None,
            }),
            _ => FactureItemValue::FactureItemProduct(FactureItemProduct {
                price: product_price,
                notes: None,
                quantity: 1,
                extra_large_size: None,
                rebate_percent: None,
                size: None,
                chest: None,
                waist: None,
                hips: None,
                color: None,
                beneficiary: None,
                floor_item: false,
            }),
        }
    }
    pub fn price(&self) -> Option<i64> {
        match &self.value {
            FactureItemValue::FactureItemProduct(i) => i.price,
            FactureItemValue::FactureItemLocation(i) => i.price,
            FactureItemValue::FactureItemAlteration(i) => i.price,
        }
    }
}

impl TryFrom<FactureItemRow> for FactureItemView {
    type Error = anyhow::Error;

    fn try_from(value: FactureItemRow) -> Result<Self, Self::Error> {
        match value.item_type.as_str() {
            "Alteration" => Ok(FactureItemView {
                id: value.id,
                facture_id: value.facture_id,
                product_id: value.product_id,
                created_at: value.created_at,
                updated_at: value.updated_at,
                value: FactureItemValue::FactureItemAlteration(FactureItemAlteration {
                    price: value.price,
                    notes: value.notes,
                    quantity: value.quantity,
                    rebate_dollar: value.rebate_dollar,
                }),
            }),
            "Location" => Ok(FactureItemView {
                id: value.id,
                facture_id: value.facture_id,
                product_id: value.product_id,
                created_at: value.created_at,
                updated_at: value.updated_at,
                value: FactureItemValue::FactureItemLocation(FactureItemLocation {
                    price: value.price,
                    notes: value.notes,
                    quantity: value.quantity,
                    beneficiary: value.beneficiary,
                    insurance: value.insurance,
                    other_costs: value.other_costs,
                }),
            }),
            "Product" => Ok(FactureItemView {
                id: value.id,
                facture_id: value.facture_id,
                product_id: value.product_id,
                created_at: value.created_at,
                updated_at: value.updated_at,
                value: FactureItemValue::FactureItemProduct(FactureItemProduct {
                    price: value.price,
                    notes: value.notes,
                    quantity: value.quantity,
                    extra_large_size: value.extra_large_size,
                    rebate_percent: value.rebate_percent,
                    size: value.size,
                    chest: value.chest,
                    waist: value.waist,
                    hips: value.hips,
                    color: value.color,
                    beneficiary: value.beneficiary,
                    floor_item: value.floor_item,
                }),
            }),

            _ => Err(anyhow::Error::msg("Invalid facture item type")),
        }
    }
}

#[derive(Debug, FromRow)]
pub struct ItemFactureFlowType {
    pub facture_id: i64,
    pub facture_item_id: i64,
    pub flow_type: String,
}

pub struct FactureComputed {
    pub total: i64,
    pub tvq: i64,
    pub tps: i64,
    pub tax_total: i64,
    pub balance: i64,
    pub total_payments: i64,
    pub total_refunds: i64,
    pub total_refundable: i64,
}

pub struct FactureItemComputed {
    pub calculated_rebate: i64,
    pub total: i64,
    pub measurements: String,
}

// Form structure for POST endpoints
#[derive(Deserialize, Debug)]
pub struct FactureItemForm {
    #[serde(rename = "product-id")]
    pub product_id: i64,
    pub quantity: Option<String>,
    pub price: Option<String>,
    pub notes: Option<String>,

    // Product-specific
    pub size: Option<String>,
    pub chest: Option<String>,
    pub waist: Option<String>,
    pub hips: Option<String>,
    pub color: Option<String>,
    pub beneficiary: Option<String>,
    #[serde(rename = "floor-item")]
    pub floor_item: Option<bool>,
    #[serde(rename = "extra-large-size")]
    pub extra_large_size_checked: Option<bool>,
    #[serde(rename = "extra-large-size-amount")]
    pub extra_large_size: Option<i64>,
    #[serde(rename = "rebate-percent")]
    pub rebate_percent: Option<String>,

    // Location-specific
    pub insurance: Option<String>,
    #[serde(rename = "other-costs")]
    pub other_costs: Option<String>,

    // Alteration-specific
    #[serde(rename = "rebate-dollar")]
    pub rebate_dollar: Option<String>,

    // Initial status of a floor item, only on creation
    pub status: Option<String>,
}

impl FactureItemForm {
    /// Enforces the fields marked `required` in the item form of `item_type`
    /// ("Product", "Location" or "Alteration"). The price, required for every
    /// type, is checked when it is parsed.
    pub fn validate_required(&self, item_type: &str) -> anyhow::Result<()> {
        match item_type {
            "Location" => {
                required_opt(self.beneficiary.as_deref(), "Le bénéficiaire est requis.")?;
            }
            "Alteration" => {
                required_opt(self.rebate_dollar.as_deref(), "Le rabais est requis.")?;
            }
            _ => {
                // Only dresses can be a non-floor item: their measurements
                // are shown, and required, when it is not one.
                if !self.floor_item.unwrap_or(false) {
                    required_opt(self.size.as_deref(), "La grandeur est requise.")?;
                    required_opt(self.chest.as_deref(), "Le buste est requis.")?;
                    required_opt(self.waist.as_deref(), "La taille est requise.")?;
                    required_opt(self.hips.as_deref(), "La hanche est requise.")?;
                    required_opt(self.color.as_deref(), "La couleur est requise.")?;
                }
            }
        }
        Ok(())
    }
}
