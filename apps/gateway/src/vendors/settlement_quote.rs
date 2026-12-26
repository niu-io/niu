//! Operator-agreed procurement amounts, not a market exchange-rate feed.
use crate::error::ApiError;
use niu_storage::{ContextPriceTier, ExactExchangeRate, StructuredProcurementTerm};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettlementQuote {
    currency: String,
    rate: String,
    confirmed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    purchase_request_fee_nanos: Option<String>,
    bands: Vec<ContextPriceTier>,
}

fn invalid() -> ApiError {
    ApiError::invalid_request("Confirm a positive settlement rate and a complete token schedule.")
}

// Round up independently per unit, so a positive charge never becomes free.
fn scaled(value: &str, multiplier: ExactExchangeRate) -> Result<String, ApiError> {
    if value.is_empty() || value.len() > 19 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let n = value.parse::<u128>().map_err(|_| invalid())?;
    let result = n
        .checked_mul(multiplier.numerator)
        .ok_or_else(invalid)?
        .div_ceil(multiplier.denominator);
    if result > 1_000_000_000_000_000 {
        return Err(invalid());
    }
    Ok(result.to_string())
}

impl SettlementQuote {
    pub(super) fn terms(
        &self,
        target: &str,
        start: &str,
    ) -> Result<Vec<StructuredProcurementTerm>, ApiError> {
        let multiplier = ExactExchangeRate::parse(&self.rate).map_err(|_| invalid())?;
        if !self.confirmed
            || !matches!(self.currency.as_str(), "USD" | "CNY")
            || (self.currency == target && multiplier.numerator != multiplier.denominator)
            || !(1..=33).contains(&self.bands.len())
            || self.bands[0].minimum_input_tokens != "0"
        {
            return Err(invalid());
        }
        let mut bands = self.bands.clone();
        for band in &mut bands {
            band.prompt_rate = scaled(&band.prompt_rate, multiplier)?;
            band.completion_rate = scaled(&band.completion_rate, multiplier)?;
            for rate in [
                &mut band.cached_prompt_rate,
                &mut band.cache_write_prompt_rate,
                &mut band.reasoning_completion_rate,
            ]
            .into_iter()
            .flatten()
            {
                *rate = scaled(rate, multiplier)?;
            }
        }
        let (base, tiers) = bands.split_first_mut().ok_or_else(invalid)?;
        niu_storage::normalize_context_tiers(tiers).map_err(|_| invalid())?;
        let mut terms = Vec::new();
        for (meter, amount) in [
            ("input_tokens", Some(&base.prompt_rate)),
            ("output_tokens", Some(&base.completion_rate)),
            ("cached_input_tokens", base.cached_prompt_rate.as_ref()),
            ("cache_write_tokens", base.cache_write_prompt_rate.as_ref()),
            ("reasoning_tokens", base.reasoning_completion_rate.as_ref()),
        ] {
            let Some(amount) = amount else { continue };
            let mut metadata = json!({"currency":target,"rate_unit":"per_1m_tokens"});
            if meter == "input_tokens" {
                metadata["settlement_quote"] = json!(self);
                if let Some(fee) = self.purchase_request_fee_nanos.as_deref() {
                    metadata["purchase_request_fee_nanos"] = json!(
                        scaled(fee, multiplier)?
                            .parse::<i64>()
                            .map_err(|_| invalid())?
                    );
                }
                metadata["settlement_tiers"] = json!(tiers);
            }
            terms.push(
                serde_json::from_value(json!({
                    "term_kind":"fixed_fee", "applies_to_dimension":meter,
                    "extra_amount_nanos":amount.parse::<i64>().map_err(|_| invalid())?,
                    "effective_from":start, "metadata":metadata
                }))
                .map_err(|_| invalid())?,
            );
        }
        Ok(terms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_settlement_preserves_meters_and_requires_confirmation() {
        let mut quote: SettlementQuote = serde_json::from_value(json!({
            "confirmed": false, "currency":"CNY", "rate":"0.14",
            "bands":[
                {"minimum_input_tokens":"0","prompt_rate":"700000001","completion_rate":"1400000000","cached_prompt_rate":"1"},
                {"minimum_input_tokens":"10","prompt_rate":"2100000000","completion_rate":"2800000000","cache_write_prompt_rate":"3"}
            ]
        })).unwrap();
        let start = "2026-01-01T00:00:00Z";
        assert!(quote.terms("USD", start).is_err());
        quote.confirmed = true;
        assert!(quote.terms("CNY", start).is_err());
        let Ok(terms) = quote.terms("USD", start) else {
            panic!("Invalid schedule")
        };
        assert_eq!(terms[0].extra_amount_nanos, Some(98_000_001));
        assert_eq!(terms[2].extra_amount_nanos, Some(1));
        assert_eq!(terms[0].metadata["settlement_quote"], json!(quote));
        let tier = &terms[0].metadata["settlement_tiers"][0];
        assert_eq!(tier["prompt_rate"], "294000000");
        assert_eq!(tier["cache_write_prompt_rate"], "1");
        quote.bands.push(quote.bands[1].clone());
        assert!(quote.terms("USD", start).is_err());
    }
}
