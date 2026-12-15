//! Platform-only, advisory price comparisons. Never used to authorize dispatch.
use crate::{AttemptCustomerTariff, RequestTokenCategories, Store, StoreError};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

impl Store {
    /// Call only after platform authorization. Do not attach this projection to
    /// customer billing, catalog, history or inference responses.
    pub async fn annotate_platform_pricing(&self, rows: &mut [Value]) -> Result<(), StoreError> {
        let aliases: Vec<&str> = rows
            .iter()
            .filter_map(|r| r["model_alias"].as_str())
            .collect();
        let costs: Vec<Value> = sqlx::query_scalar(include_str!("pricing_health.sql"))
            .bind(&aliases)
            .fetch_all(&self.pool)
            .await?;
        for row in rows {
            let schedule = row.get("schedule").unwrap_or(row).clone();
            let matching: Vec<&Value> = costs
                .iter()
                .filter(|c| c["model_alias"] == row["model_alias"])
                .collect();
            row["pricing_health"] =
                build_pricing_health(&schedule, row["currency"].as_str().unwrap_or(""), &matching);
        }
        Ok(())
    }

    /// Y1 (.150, 223–224): Attach the most recent actual settled customer debit
    /// billed directly under each standard price head (`promotion_revision IS NULL`),
    /// deriving itemized lines strictly from the immutable billed tariff revision
    /// snapshot (`customer_tariff_revisions`), NEVER from today's current schedule.
    /// Call only after explicit platform administrator authorization.
    pub async fn annotate_standard_price_latest_charges(
        &self,
        rows: &mut [Value],
    ) -> Result<(), StoreError> {
        let price_ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|r| r["price_id"].as_str().and_then(|s| Uuid::parse_str(s).ok()))
            .collect();
        if price_ids.is_empty() {
            return Ok(());
        }
        let db_rows = sqlx::query(
            r#"SELECT DISTINCT ON (rtm.price_id)
                    rtm.price_id,
                    rtm.standard_revision,
                    a.resource_id AS model_alias,
                    proj.name AS workspace_name,
                    to_char(
                        COALESCE(a.completed_at, a.created_at) AT TIME ZONE 'UTC',
                        'YYYY-MM-DD"T"HH24:MI:SS"Z"'
                    ) AS billed_at,
                    c.currency,
                    c.amount_nanos,
                    a.prompt_tokens,
                    a.completion_tokens,
                    r.prompt_rate,
                    r.completion_rate,
                    r.cached_prompt_rate,
                    r.reasoning_completion_rate,
                    r.cache_write_prompt_rate,
                    r.context_tiers,
                    r.minimum_charge_nanos,
                    r.request_fee_nanos,
                    rtc.cached_input_tokens,
                    rtc.reasoning_output_tokens,
                    rtc.cache_write_input_tokens
             FROM retail_text_materializations rtm
             JOIN customer_charges c ON c.revision_id = rtm.revision_id
             JOIN customer_activity_charges posted
               ON posted.organization_id = c.organization_id
              AND posted.project_id = c.project_id
              AND posted.attempt_id = c.attempt_id
             JOIN attempts a ON a.id = c.attempt_id
             JOIN projects proj ON proj.id = c.project_id
             JOIN customer_tariff_revisions r ON r.id = c.revision_id
             LEFT JOIN request_token_categories rtc ON rtc.attempt_id = c.attempt_id
             WHERE rtm.price_id = ANY($1)
               AND rtm.promotion_revision IS NULL
               AND a.execution = 'confirmed_completed'
               AND a.prompt_tokens IS NOT NULL
               AND a.completion_tokens IS NOT NULL
             ORDER BY rtm.price_id, COALESCE(a.completed_at, a.created_at) DESC, c.attempt_id DESC"#,
        )
        .bind(&price_ids)
        .fetch_all(&self.pool)
        .await?;

        let mut by_price_id: HashMap<Uuid, (Uuid, Value)> = HashMap::with_capacity(db_rows.len());
        for db_row in db_rows {
            let price_id: Uuid = db_row.get("price_id");
            let standard_revision: Uuid = db_row.get("standard_revision");
            let context_tiers: Vec<crate::ContextPriceTier> =
                match serde_json::from_value(db_row.get("context_tiers")) {
                    Ok(tiers) => tiers,
                    Err(_) => continue,
                };
            let currency: String = db_row.get("currency");
            let tariff = AttemptCustomerTariff {
                currency: currency.clone(),
                prompt_rate: db_row.get("prompt_rate"),
                completion_rate: db_row.get("completion_rate"),
                cached_prompt_rate: db_row.get("cached_prompt_rate"),
                reasoning_completion_rate: db_row.get("reasoning_completion_rate"),
                cache_write_prompt_rate: db_row.get("cache_write_prompt_rate"),
                context_tiers,
                minimum_charge_nanos: db_row.get("minimum_charge_nanos"),
                request_fee_nanos: db_row.get("request_fee_nanos"),
            };
            let prompt: i64 = db_row.get("prompt_tokens");
            let completion: i64 = db_row.get("completion_tokens");
            let settled_total: i64 = db_row.get("amount_nanos");
            let categories = RequestTokenCategories {
                cached_input_tokens: db_row.get("cached_input_tokens"),
                cache_write_input_tokens: db_row.get("cache_write_input_tokens"),
                reasoning_output_tokens: db_row.get("reasoning_output_tokens"),
            };
            let Some(breakdown) =
                tariff.compute_breakdown(prompt, completion, Some(categories), settled_total)
            else {
                continue;
            };
            let Ok(breakdown_json) = serde_json::to_value(breakdown) else {
                continue;
            };
            let billed_at: String = db_row.get("billed_at");
            let model_alias: String = db_row.get("model_alias");
            let workspace_name: String = db_row.get("workspace_name");
            by_price_id.insert(
                price_id,
                (
                    standard_revision,
                    json!({
                        "model_alias": model_alias,
                        "workspace_name": workspace_name,
                        "billed_at": billed_at,
                        "currency": currency,
                        "amount_nanos": settled_total.to_string(),
                        "breakdown": breakdown_json,
                    }),
                ),
            );
        }

        for row in rows {
            let Some(price_id) = row["price_id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
            else {
                continue;
            };
            if let Some((billed_standard_rev, mut charge)) = by_price_id.remove(&price_id) {
                let current_rev = row["revision"]
                    .as_str()
                    .and_then(|s| Uuid::parse_str(s).ok());
                charge["matches_current_revision"] =
                    json!(current_rev == Some(billed_standard_rev));
                row["latest_charge"] = charge;
            }
        }
        Ok(())
    }
}

fn build_pricing_health(schedule: &Value, currency: &str, matching: &[&Value]) -> Value {
    let configured_routes = matching.iter().filter(|c| c["configured"] == true).count();
    let ready: Vec<&&Value> = matching
        .iter()
        .filter(|c| c["supply_ready"] == true)
        .collect();
    let active_supply_routes = ready.len();
    let active_providers: Vec<String> = ready
        .iter()
        .filter_map(|c| {
            c["provider"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(ToOwned::to_owned)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let supply_status = if active_supply_routes > 0 {
        "active"
    } else if configured_routes > 0 {
        "inactive"
    } else {
        "unconfigured"
    };

    let targets: Vec<&Value> = ready.into_iter().copied().collect();

    let mut checks = Vec::new();
    for cost in targets {
        checks.push(compare(schedule, currency, cost));
    }
    if checks.is_empty() {
        checks.push(json!({"status":"comparison_unavailable","message":"No active Provider supply route is available for comparison.","dimensions":[]}));
    }
    json!({
        "checks": checks,
        "advisory": true,
        "supply_status": supply_status,
        "active_supply_routes": active_supply_routes,
        "active_providers": active_providers,
    })
}

fn rate(value: &Value, field: &str, fallback: &str) -> Option<i128> {
    let value = if value[field].is_null() {
        &value[fallback]
    } else {
        &value[field]
    };
    value.as_str()?.parse::<i128>().ok().filter(|n| *n >= 0)
}
fn threshold(tier: &Value) -> Option<i64> {
    tier["minimum_input_tokens"].as_str()?.parse().ok()
}
fn at(schedule: &Value, input: i64) -> &Value {
    schedule["context_tiers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| threshold(t).is_some_and(|n| n <= input))
        .max_by_key(|t| threshold(t))
        .unwrap_or(schedule)
}
fn compare(sell: &Value, currency: &str, cost: &Value) -> Value {
    let mut result = json!({"route":cost["route"],"provider":cost["provider"],"status":"comparison_unavailable","dimensions":[]});
    if cost["configured"] != true {
        result["message"] =
            json!("No managed Provider price is available for this route comparison.");
        return result;
    }
    if sell["kind"] == "media" && cost["rate_kind"] == "media" {
        return compare_media(sell, currency, cost, result);
    }
    if sell["kind"] == "media" || cost["rate_kind"] == "media" {
        result["message"] = json!("The selling and purchase prices use different billing meters.");
        return result;
    }
    if cost["schedule"].is_null() {
        result["status"] = json!("missing_provider_price");
        result["message"] = json!("Configure a Provider price before dispatch.");
        return result;
    }
    if cost["currency"].as_str() != Some(currency) {
        result["message"] = json!("Currencies differ; no exchange rate is assumed.");
        return result;
    }
    let buy = &cost["schedule"];
    let mut boundaries = BTreeSet::from([0]);
    for schedule in [sell, buy] {
        for tier in schedule["context_tiers"].as_array().into_iter().flatten() {
            let Some(n) = threshold(tier) else {
                return result;
            };
            boundaries.insert(n);
        }
    }
    let mut dimensions = Vec::new();
    let mut rates = Vec::new();
    for input in boundaries {
        let selling = at(sell, input);
        let purchase = at(buy, input);
        for (field, fallback, label) in [
            ("prompt_rate", "prompt_rate", "Input"),
            ("completion_rate", "completion_rate", "Output"),
            ("cached_prompt_rate", "prompt_rate", "Cache read"),
            ("cache_write_prompt_rate", "prompt_rate", "Cache write"),
            (
                "reasoning_completion_rate",
                "completion_rate",
                "Reasoning output",
            ),
        ] {
            let (Some(s), Some(c)) = (
                rate(selling, field, fallback),
                rate(purchase, field, fallback),
            ) else {
                result["message"] = json!("A required price dimension is missing.");
                return result;
            };
            rates.push(json!({
                "dimension": label, "minimum_input_tokens": input.to_string(),
                "selling": s.to_string(), "purchase": c.to_string()
            }));
            if s < c {
                dimensions
                    .push(json!({"dimension":label,"minimum_input_tokens":input.to_string()}));
            }
        }
    }
    result["status"] = json!(if dimensions.is_empty() {
        "no_lower_unit_rates"
    } else {
        "below_cost"
    });
    result["dimensions"] = json!(dimensions);
    result["rates"] = json!(rates);
    result["message"] = json!(
        "Unit-rate comparison only. Fixed fees, minimum charges, usage mix and promotions affect the final request margin. Supply eligibility is checked separately."
    );
    result
}

fn compare_media(sell: &Value, currency: &str, cost: &Value, mut result: Value) -> Value {
    let cards: Vec<&Value> = cost["media_cards"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|card| {
            let tariff = &card["tariff"];
            tariff["dimensions"]["channel"] == sell["dimensions"]["channel"]
                && tariff["dimensions"]["resolution"] == sell["dimensions"]["resolution"]
                && tariff["dimensions"]["reference_video"] == sell["dimensions"]["reference_video"]
                && tariff["meter"] == sell["meter"]
        })
        .collect();
    if cards.len() != 1 {
        result["message"] =
            json!("No unique effective Provider media rate matches these billing dimensions.");
        return result;
    }
    let card = cards[0];
    let buy = &card["tariff"];
    if buy["currency"].as_str() != Some(currency)
        || card["discounts"].as_array().is_none_or(|v| !v.is_empty())
        || sell["minimum_quantity"] != buy["minimum_quantity"]
        || sell["rounding"] != buy["rounding"]
    {
        result["message"] = json!(
            "Currency, Provider discounts, minimum quantity or rounding require a request-specific comparison."
        );
        return result;
    }
    let ratio = |value: &Value| -> Option<(u128, u128)> {
        let integer = |v: &Value| {
            v.as_str()
                .and_then(|v| v.parse::<u128>().ok())
                .or_else(|| v.as_u64().map(u128::from))
        };
        let amount = integer(&value["amount_units"])?;
        let numerator = integer(&value["per_quantity"]["numerator"])?;
        let denominator = integer(&value["per_quantity"]["denominator"])?;
        let scale = u32::try_from(value["decimal_places"].as_u64()?).ok()?;
        if numerator == 0 || denominator == 0 {
            return None;
        }
        Some((
            amount.checked_mul(denominator)?,
            numerator.checked_mul(10u128.checked_pow(scale)?)?,
        ))
    };
    let compare = || -> Option<bool> {
        let (s, sd) = ratio(sell)?;
        let (c, cd) = ratio(buy)?;
        Some(s.checked_mul(cd)? < c.checked_mul(sd)?)
    };
    let Some(below) = compare() else {
        result["message"] =
            json!("Exact media comparison exceeds supported arithmetic or has missing dimensions.");
        return result;
    };
    result["status"] = json!(if below {
        "below_cost"
    } else {
        "no_lower_unit_rates"
    });
    result["message"] = json!(
        "Matching effective media unit rates. Supply eligibility and actual request charges are checked separately."
    );
    // Stored media cards may encode integer amounts as JSON numbers. Preserve their
    // precision across the JavaScript boundary, including in older revisions.
    let integer_string = |value: &Value| {
        value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string())
    };
    let unit_price = |tariff: &Value| {
        json!({
            "amount_units": integer_string(&tariff["amount_units"]),
            "decimal_places": tariff["decimal_places"],
            "per_quantity": {
                "numerator": integer_string(&tariff["per_quantity"]["numerator"]),
                "denominator": integer_string(&tariff["per_quantity"]["denominator"])
            }
        })
    };
    result["media_rates"] =
        json!({"meter":sell["meter"],"selling":unit_price(sell),"purchase":unit_price(buy)});
    if below {
        result["dimensions"] = json!([{ "dimension":sell["meter"], "minimum_input_tokens":"0" }]);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{build_pricing_health, compare};
    use serde_json::json;

    #[test]
    fn compares_text_rates_across_union_of_context_tiers() {
        let sell = json!({
            "kind": "text",
            "prompt_rate": "1000",
            "completion_rate": "2000",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null,
            "context_tiers": [{
                "minimum_input_tokens": "128000",
                "prompt_rate": "1500",
                "completion_rate": "2500",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null
            }]
        });
        let cost = json!({
            "route": "gpt-4o",
            "provider": "Acme Provider",
            "configured": true,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": {
                "prompt_rate": "900",
                "completion_rate": "1800",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "context_tiers": [{
                    "minimum_input_tokens": "128000",
                    "prompt_rate": "1600",
                    "completion_rate": "2400",
                    "cached_prompt_rate": null,
                    "cache_write_prompt_rate": null,
                    "reasoning_completion_rate": null
                }]
            }
        });
        let check = compare(&sell, "USD", &cost);
        assert_eq!(check["status"], "below_cost");
        let dims = check["dimensions"].as_array().expect("dimensions array");
        assert!(
            dims.iter()
                .any(|d| d["dimension"] == "Input" && d["minimum_input_tokens"] == "128000")
        );
    }

    #[test]
    fn compares_matching_media_unit_rates_and_rejects_discounted_cards() {
        let sell = json!({
            "kind": "media",
            "dimensions": {
                "model": "sora-v1",
                "channel": "default",
                "resolution": "1080p",
                "reference_video": false
            },
            "meter": "output_seconds",
            "amount_units": "50",
            "decimal_places": 2,
            "per_quantity": { "numerator": "1", "denominator": "1" },
            "minimum_quantity": { "numerator": "5", "denominator": "1" },
            "rounding": "ceil_whole"
        });
        let cost = json!({
            "route": "sora-v1",
            "provider": "Video Provider",
            "configured": true,
            "currency": null,
            "rate_kind": "media",
            "schedule": {},
            "media_cards": [{
                "tariff": {
                    "currency": "USD",
                    "dimensions": {
                        "model": "sora-v1",
                        "channel": "default",
                        "resolution": "1080p",
                        "reference_video": false
                    },
                    "meter": "output_seconds",
                    "amount_units": "75",
                    "decimal_places": 2,
                    "per_quantity": { "numerator": "1", "denominator": "1" },
                    "minimum_quantity": { "numerator": "5", "denominator": "1" },
                    "rounding": "ceil_whole"
                },
                "discounts": []
            }]
        });
        let below = compare(&sell, "USD", &cost);
        assert_eq!(below["status"], "below_cost");
        assert_eq!(below["dimensions"][0]["dimension"], "output_seconds");

        let mut discounted = cost.clone();
        discounted["media_cards"][0]["discounts"] = json!([{"percent": 10}]);
        let incomparable = compare(&sell, "USD", &discounted);
        assert_eq!(incomparable["status"], "comparison_unavailable");
    }

    #[test]
    fn compares_the_smallest_recorded_positive_provider_quote() {
        let sell = json!({
            "kind": "text",
            "prompt_rate": "0",
            "completion_rate": "0",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null,
            "context_tiers": []
        });
        let quoted_cost = json!({
            "route": "qiniu/conatus-free",
            "provider": "Qiniu",
            "configured": true,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": {
                "prompt_rate": "1",
                "completion_rate": "1",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "context_tiers": []
            }
        });
        assert_eq!(compare(&sell, "USD", &quoted_cost)["status"], "below_cost");

        let mut free_cost = quoted_cost;
        free_cost["schedule"]["prompt_rate"] = json!("0");
        free_cost["schedule"]["completion_rate"] = json!("0");
        assert_eq!(
            compare(&sell, "USD", &free_cost)["status"],
            "no_lower_unit_rates"
        );
    }

    #[test]
    fn summarizes_active_inactive_and_unconfigured_supply_readiness() {
        let sell = json!({
            "kind": "text",
            "prompt_rate": "1000",
            "completion_rate": "2000",
            "cached_prompt_rate": null,
            "cache_write_prompt_rate": null,
            "reasoning_completion_rate": null,
            "context_tiers": []
        });
        let active = json!({
            "route": "qiniu/conatus-free",
            "provider": "Qiniu",
            "configured": true,
            "supply_ready": true,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": {
                "prompt_rate": "0",
                "completion_rate": "0",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "context_tiers": []
            }
        });
        let disabled = json!({
            "route": "qiniu/deepseek-v4.1-flash",
            "provider": "FastRouter",
            "configured": true,
            "supply_ready": false,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": null
        });
        let unconfigured = json!({
            "route": "legacy/removed",
            "provider": null,
            "configured": false,
            "supply_ready": false,
            "currency": null,
            "rate_kind": null,
            "schedule": null
        });

        let active_health = build_pricing_health(&sell, "USD", &[&active, &disabled]);
        assert_eq!(active_health["supply_status"], "active");
        assert_eq!(active_health["active_supply_routes"], 1);
        assert_eq!(active_health["active_providers"], json!(["Qiniu"]));
        // Active supply routes take precedence over disabled routes for unit-rate checks.
        assert_eq!(active_health["checks"].as_array().unwrap().len(), 1);
        assert_eq!(active_health["checks"][0]["status"], "no_lower_unit_rates");

        let inactive_health = build_pricing_health(&sell, "USD", &[&disabled]);
        assert_eq!(inactive_health["supply_status"], "inactive");
        assert_eq!(inactive_health["active_supply_routes"], 0);
        assert_eq!(inactive_health["active_providers"], json!([]));
        assert_eq!(
            inactive_health["checks"][0]["status"],
            "comparison_unavailable"
        );

        let disabled_expensive = json!({
            "route": "qiniu/deepseek-v4.1-flash",
            "provider": "FastRouter",
            "configured": true,
            "supply_ready": false,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": {
                "prompt_rate": "9000",
                "completion_rate": "18000",
                "cached_prompt_rate": null,
                "cache_write_prompt_rate": null,
                "reasoning_completion_rate": null,
                "context_tiers": []
            }
        });
        let inactive_expensive_health = build_pricing_health(&sell, "USD", &[&disabled_expensive]);
        assert_eq!(inactive_expensive_health["supply_status"], "inactive");
        assert_ne!(
            inactive_expensive_health["checks"][0]["status"],
            "below_cost"
        );

        // Equal 100% Provider unit rates (no discount) across all dimensions never report below_cost.
        let equal_sell = json!({
            "kind": "text",
            "prompt_rate": "3000000000",
            "completion_rate": "15000000000",
            "cached_prompt_rate": "300000000",
            "cache_write_prompt_rate": "3750000000",
            "reasoning_completion_rate": null,
            "context_tiers": [{
                "minimum_input_tokens": "200000",
                "prompt_rate": "6000000000",
                "completion_rate": "22500000000",
                "cached_prompt_rate": "600000000",
                "cache_write_prompt_rate": "7500000000",
                "reasoning_completion_rate": null
            }]
        });
        let equal_cost = json!({
            "route": "openrouter/claude-sonnet-4",
            "provider": "OpenRouter",
            "configured": true,
            "supply_ready": true,
            "currency": "USD",
            "rate_kind": "text",
            "schedule": {
                "prompt_rate": "3000000000",
                "completion_rate": "15000000000",
                "cached_prompt_rate": "300000000",
                "cache_write_prompt_rate": "3750000000",
                "reasoning_completion_rate": null,
                "context_tiers": [{
                    "minimum_input_tokens": "200000",
                    "prompt_rate": "6000000000",
                    "completion_rate": "22500000000",
                    "cached_prompt_rate": "600000000",
                    "cache_write_prompt_rate": "7500000000",
                    "reasoning_completion_rate": null
                }]
            }
        });
        assert_eq!(
            compare(&equal_sell, "USD", &equal_cost)["status"],
            "no_lower_unit_rates"
        );

        let unconfigured_health = build_pricing_health(&sell, "USD", &[&unconfigured]);
        assert_eq!(unconfigured_health["supply_status"], "unconfigured");
        assert_eq!(unconfigured_health["active_supply_routes"], 0);
    }
}
