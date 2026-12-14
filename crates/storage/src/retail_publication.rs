//! Platform retail publication. Configuration writes do not grant sellable supply.
use crate::{OperatorAuditActor, RetailSchedule, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetailStandardPublication {
    pub model_alias: String,
    pub currency: String,
    pub schedule: RetailSchedule,
    pub expected_version: String,
    pub idempotency_key: Uuid,
    #[serde(default)]
    pub reason: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetailPromotionPublication {
    pub baseline_revision: Uuid,
    #[serde(deserialize_with = "required_optional_uuid")]
    pub customer_organization_id: Option<Uuid>,
    pub schedule: RetailSchedule,
    pub effective_from: String,
    pub effective_until: String,
    pub expected_version: String,
    pub idempotency_key: Uuid,
    pub reason: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetailPromotionRetirement {
    pub effective_until: String,
    pub expected_version: String,
    pub idempotency_key: Uuid,
    pub reason: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerPricingItemInput {
    pub price_id: Uuid,
    #[serde(default)]
    pub schedule: Option<RetailSchedule>,
    #[serde(default)]
    pub valid_seconds: Option<i64>,
    #[serde(default)]
    pub effective_from: Option<i64>,
    #[serde(default)]
    pub effective_until: Option<i64>,
    #[serde(default)]
    pub expected_version: Option<i64>,
    /// BA1 .136 (366–368): Target one exact promotion revision to cancel/retire without
    /// touching any current active or unrelated scheduled promotions.
    #[serde(default)]
    pub cancel_promotion_id: Option<Uuid>,
    /// When true alongside `cancel_promotion_id`, require the target promotion to still be
    /// unstarted (`effective_from > now`), returning Conflict if the start boundary has passed.
    #[serde(default)]
    pub require_scheduled: bool,
    /// BD1 .139 (381–383): Optional target agreement ID when explicitly editing one existing
    /// underlying agreement (preserving its priority layer below any temporary override).
    #[serde(default)]
    pub replace_agreement_id: Option<Uuid>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, sqlx::FromRow)]
struct PersistedCustomerAgreement {
    id: Uuid,
    head_id: Uuid,
    baseline_revision: Uuid,
    schedule: Value,
    effective_from: i64,
    effective_until: i64,
    priority: i64,
    reason: String,
    created_at: String,
}

#[derive(Clone, Debug)]
struct EffectiveTimelineSlice {
    effective_from: i64,
    effective_until: i64,
    agreement_id: Uuid,
    baseline_revision: Uuid,
    schedule: Value,
    reason: String,
}

/// BD1 .139: Materialize a disjoint, gap-free effective timeline over `[now, MAX)` from
/// persisted commercial agreements layered by descending `priority`.
fn materialize_effective_timeline(
    agreements: &[PersistedCustomerAgreement],
    now: i64,
) -> Vec<EffectiveTimelineSlice> {
    let active: Vec<&PersistedCustomerAgreement> = agreements
        .iter()
        .filter(|a| a.effective_until > now && a.effective_from < a.effective_until)
        .collect();
    if active.is_empty() {
        return Vec::new();
    }
    let mut points: Vec<i64> = Vec::with_capacity(active.len() * 2);
    for a in &active {
        points.push(a.effective_from.max(now));
        points.push(a.effective_until);
    }
    points.sort_unstable();
    points.dedup();

    let mut slices: Vec<EffectiveTimelineSlice> = Vec::new();
    for pair in points.windows(2) {
        let seg_from = pair[0];
        let seg_until = pair[1];
        if seg_from >= seg_until {
            continue;
        }
        let winner = active
            .iter()
            .filter(|a| a.effective_from <= seg_from && seg_until <= a.effective_until)
            .max_by(|left, right| left.priority.cmp(&right.priority).then(left.id.cmp(&right.id)))
            .copied();
        let Some(winner) = winner else {
            continue;
        };
        if let Some(last) = slices.last_mut()
            && last.agreement_id == winner.id
            && last.effective_until == seg_from
        {
            last.effective_until = seg_until;
        } else {
            slices.push(EffectiveTimelineSlice {
                effective_from: seg_from,
                effective_until: seg_until,
                agreement_id: winner.id,
                baseline_revision: winner.baseline_revision,
                schedule: winner.schedule.clone(),
                reason: winner.reason.clone(),
            });
        }
    }
    slices
}

/// BD1 .139 (380–383): Compute the exact schedule that applies over `[window_from, window_until)`
/// if `excluded_id` were absent (either a continuing lower-priority agreement or standard price).
fn fallback_agreement_for_window(
    agreements: &[PersistedCustomerAgreement],
    excluded_id: Uuid,
    window_from: i64,
    window_until: i64,
) -> Option<&PersistedCustomerAgreement> {
    agreements
        .iter()
        .filter(|a| {
            a.id != excluded_id
                && a.effective_from < window_until
                && a.effective_until > window_from
        })
        .max_by(|left, right| {
            let left_covers = left.effective_from <= window_from && left.effective_until >= window_until;
            let right_covers = right.effective_from <= window_from && right.effective_until >= window_until;
            left_covers
                .cmp(&right_covers)
                .then(left.priority.cmp(&right.priority))
                .then(left.id.cmp(&right.id))
        })
}

fn agreement_to_json(
    a: &PersistedCustomerAgreement,
    all_for_head: &[PersistedCustomerAgreement],
    standard_schedule: &Value,
    as_of: i64,
) -> Value {
    let fallback = fallback_agreement_for_window(
        all_for_head,
        a.id,
        a.effective_from.max(as_of),
        a.effective_until,
    );
    let is_temporary_override = fallback.is_some_and(|under| under.priority < a.priority);
    let (fallback_schedule, fallback_reason) = match fallback {
        Some(under) => (under.schedule.clone(), Some(under.reason.clone())),
        None => (standard_schedule.clone(), None),
    };
    json!({
        "id": a.id,
        "revision": a.id,
        "version": a.priority.to_string(),
        "created_at": a.created_at,
        "reason": a.reason,
        "baseline_revision": a.baseline_revision,
        "schedule": a.schedule,
        "effective_from": a.effective_from.to_string(),
        "effective_until": a.effective_until.to_string(),
        "eligibility_until": a.effective_until.to_string(),
        "priority": a.priority,
        "state": if as_of < a.effective_from { "scheduled" } else { "within_period" },
        "is_temporary_override": is_temporary_override,
        "fallback_schedule": fallback_schedule,
        "fallback_reason": fallback_reason,
    })
}
pub(crate) fn required_optional_uuid<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Uuid>, D::Error> {
    Option::<Uuid>::deserialize(deserializer)
}
fn integer(value: &str, maximum: i64) -> Result<i64, StoreError> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return Err(StoreError::InvalidPrice);
    }
    value
        .parse::<i64>()
        .ok()
        .filter(|v| *v <= maximum)
        .ok_or(StoreError::InvalidPrice)
}
fn reason(value: &str) -> Result<(), StoreError> {
    if value.is_empty()
        || value != value.trim()
        || value.chars().count() > 500
        || value.chars().any(char::is_control)
    {
        return Err(StoreError::InvalidPrice);
    }
    Ok(())
}
async fn lock_key(tx: &mut Transaction<'_, Postgres>, key: Uuid) -> Result<(), StoreError> {
    // Global key serialization precedes identity locks. It avoids surfacing a
    // unique-key database error when two different heads reuse the same key.
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,311))")
        .bind(key.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}
async fn retry(
    tx: &mut Transaction<'_, Postgres>,
    key: Uuid,
    intent: &Value,
) -> Result<Option<Value>, StoreError> {
    let prior: Option<(Uuid,Uuid,i64,Value)> = sqlx::query_as("SELECT id,head_id,version,intent FROM platform_retail_price_changes WHERE idempotency_key=$1")
        .bind(key).fetch_optional(&mut **tx).await?;
    match prior {
        Some((revision, head, version, saved)) if saved == *intent => Ok(Some(
            json!({"price_id":head,"revision":revision,"version":version.to_string()}),
        )),
        Some(_) => Err(StoreError::Conflict),
        None => Ok(None),
    }
}
struct Change<'a> {
    action: &'a str,
    key: Uuid,
    intent: Value,
    reason: &'a str,
    actor: OperatorAuditActor,
}
async fn change(
    tx: &mut Transaction<'_, Postgres>,
    head: Uuid,
    version: i64,
    record: Change<'_>,
) -> Result<Uuid, StoreError> {
    let Change {
        action,
        key,
        intent,
        reason,
        actor,
    } = record;
    let id = Uuid::new_v4();
    let (kind, operator) = actor.kind_and_id();
    sqlx::query("INSERT INTO platform_retail_price_changes(id,head_id,version,action,idempotency_key,intent,reason,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(id).bind(head).bind(version).bind(action).bind(key).bind(intent).bind(reason).bind(kind).bind(operator).execute(&mut **tx).await?;
    Ok(id)
}
async fn lock_version(
    tx: &mut Transaction<'_, Postgres>,
    head: Uuid,
    expected: i64,
) -> Result<i64, StoreError> {
    let current: Option<i64> = sqlx::query_scalar(
        "SELECT version FROM platform_retail_price_heads WHERE id=$1 FOR NO KEY UPDATE",
    )
    .bind(head)
    .fetch_optional(&mut **tx)
    .await?;
    if current != Some(expected) {
        return Err(StoreError::Conflict);
    }
    expected.checked_add(1).ok_or(StoreError::Conflict)
}
impl Store {
    /// Platform-only company names for promotions; no financial account join.
    pub async fn retail_customer_targets(
        &self,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Value, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let (companies, next) =
            Self::platform_company_page_in_tx(&mut snapshot, after, limit).await?;
        crate::commit_tx(snapshot).await?;
        let data: Vec<Value> = companies
            .into_iter()
            .map(|company| json!({"organization_id":company.id,"organization_name":company.name,"created_at":company.created_at}))
            .collect();
        Ok(json!({"data":data,"next_after":next}))
    }
    /// Registered standard-price identities, including disabled configuration.
    /// This metadata read never establishes qualification or dispatch readiness.
    pub async fn registered_retail_models(
        &self,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Value, StoreError> {
        if !(1..=100).contains(&limit) || after.is_some_and(|v| v.is_empty() || v.len() > 200) {
            return Err(StoreError::InvalidPrice);
        }
        let value: Value = sqlx::query_scalar(include_str!("registered_retail_models.sql"))
            .bind(after)
            .bind(limit)
            .fetch_one(&self.pool)
            .await?;
        if value["cursor_valid"] != true {
            return Err(StoreError::Conflict);
        }
        let data: Vec<Value> = value["data"].as_array().ok_or(StoreError::InvalidPrice)?
            .iter().map(|row| {
                let media = serde_json::from_value::<niu_media::VideoSchema>(row["media_schema"].clone()).ok()
                    .filter(|schema| schema.validate().is_ok() && row["model_alias"] == schema.model_alias && row["upstream_model"] == schema.upstream_model)
                    .and_then(|schema| schema.output.as_ref().map(|output| {
                        let resolutions: std::collections::BTreeSet<_> = output.specifications.iter().map(|spec| spec.resolution.clone()).collect();
                        json!({"channel":schema.channel,"resolutions":resolutions,"reference_video":schema.inputs.contains_key("video_url"),"meter":output.estimator.meter()})
                    }));
                // Return decision-relevant choices, never raw schemas or upstream identities.
                let text = row["text_candidates"].as_array().is_some_and(|candidates| candidates.iter().any(|candidate| {
                    if candidate["video"] == true { return false; }
                    if let Some(outputs) = candidate["outputs"].as_array().filter(|outputs| !outputs.is_empty()) {
                        return outputs.iter().any(|output| output == "text");
                    }
                    ![&row["model_alias"], &candidate["alias"], &candidate["upstream"]].into_iter()
                        .filter_map(Value::as_str).any(niu_media::has_non_chat_modality_token)
                }));
                json!({"model_alias":row["model_alias"],"media":media,"text":text})
            }).collect();
        Ok(json!({"data":data, "next_after":value["next_after"]}))
    }
    /// Caller must independently authenticate platform administration. New
    /// standards take effect at commit; finite promotion terms remain intact.
    pub async fn publish_retail_standard(
        &self,
        mut input: RetailStandardPublication,
        actor: OperatorAuditActor,
    ) -> Result<Value, StoreError> {
        input.schedule.canonicalize()?;
        input.schedule.validate_identity(
            &input.model_alias,
            input.schedule.kind(),
            input.schedule.dimensions(),
        )?;
        if input.currency.len() != 3 || !input.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(StoreError::InvalidPrice);
        }
        if !input.reason.is_empty() {
            reason(&input.reason)?;
        }
        let expected = integer(&input.expected_version, i64::MAX - 1)?;
        input.expected_version = expected.to_string();
        let intent = json!({"action":"standard_published","input":input});
        let mut tx = self.begin_bounded_recording().await?;
        lock_key(&mut tx, input.idempotency_key).await?;
        if let Some(result) = retry(&mut tx, input.idempotency_key, &intent).await? {
            crate::commit_tx(tx).await?;
            return Ok(result);
        }
        let registered:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM vendor_models m WHERE (m.alias=$1 OR m.canonical_model_id=$1) AND NOT EXISTS(SELECT 1 FROM personal_vendor_ownership p WHERE p.vendor_id=m.vendor_id) UNION ALL SELECT 1 FROM model_route_pools WHERE alias=$1)")
            .bind(&input.model_alias).fetch_one(&mut *tx).await?;
        if !registered {
            return Err(StoreError::Conflict);
        }
        let dimensions = input
            .schedule
            .dimensions()
            .map(|v| serde_json::to_value(v).map_err(|_| StoreError::InvalidPrice))
            .transpose()?
            .unwrap_or(json!({}));
        let meter = input.schedule.meter().unwrap_or("");
        sqlx::query("INSERT INTO platform_retail_price_heads(id,model_alias,currency,rate_kind,dimensions,meter) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(model_alias,currency,rate_kind,dimensions,meter) DO NOTHING")
            .bind(Uuid::new_v4()).bind(&input.model_alias).bind(&input.currency).bind(input.schedule.kind()).bind(&dimensions).bind(meter).execute(&mut *tx).await?;
        let head:Uuid=sqlx::query_scalar("SELECT id FROM platform_retail_price_heads WHERE model_alias=$1 AND currency=$2 AND rate_kind=$3 AND dimensions=$4 AND meter=$5")
            .bind(&input.model_alias).bind(&input.currency).bind(input.schedule.kind()).bind(dimensions).bind(meter).fetch_one(&mut *tx).await?;
        let next = lock_version(&mut tx, head, expected).await?;
        let revision = change(
            &mut tx,
            head,
            next,
            Change {
                action: "standard_published",
                key: input.idempotency_key,
                intent,
                reason: &input.reason,
                actor,
            },
        )
        .await?;
        sqlx::query(
            "INSERT INTO platform_retail_standard_revisions(id,head_id,schedule) VALUES($1,$2,$3)",
        )
        .bind(revision)
        .bind(head)
        .bind(json!(input.schedule))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE platform_retail_price_heads SET version=$2,current_revision=$3 WHERE id=$1",
        )
        .bind(head)
        .bind(next)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        // Wake any awaiting-retail discovered models on enabled keys for this canonical model
        // so the readiness worker immediately runs bounded live verification & publishes!
        sqlx::query(
            r#"
            UPDATE vendor_model_readiness r
            SET
                stage = 'discovered',
                error_code = NULL,
                next_check_at = statement_timestamp(),
                updated_at = statement_timestamp()
            FROM vendors v
            WHERE r.vendor_id = v.id
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
              AND (r.canonical_model_id = $1 OR r.route_alias = $1 OR r.upstream_model = $1)
              AND r.stage IN ('pricing_required', 'awaiting_pricing', 'discovered')
              AND r.pricing_status IN ('quoted', 'contract_applied', 'existing_offer')
            "#,
        )
        .bind(&input.model_alias)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(json!({"price_id":head,"revision":revision,"version":next.to_string()}))
    }

    /// One finite explicit resulting-price rule. Customer scope wins over global
    /// at admission; this write never multiplies rules or rewrites snapshots.
    pub async fn publish_retail_promotion(
        &self,
        head: Uuid,
        mut input: RetailPromotionPublication,
        actor: OperatorAuditActor,
    ) -> Result<Value, StoreError> {
        input.schedule.canonicalize()?;
        reason(&input.reason)?;
        let from = integer(&input.effective_from, 253402300799)?;
        let until = integer(&input.effective_until, 253402300799)?;
        let expected = integer(&input.expected_version, i64::MAX - 1)?;
        if until <= from {
            return Err(StoreError::InvalidPrice);
        }
        input.effective_from = from.to_string();
        input.effective_until = until.to_string();
        input.expected_version = expected.to_string();
        let intent = json!({"action":"promotion_published","price_id":head,"input":input});
        let mut tx = self.begin_bounded_recording().await?;
        lock_key(&mut tx, input.idempotency_key).await?;
        if let Some(result) = retry(&mut tx, input.idempotency_key, &intent).await? {
            crate::commit_tx(tx).await?;
            return Ok(result);
        }
        let next = lock_version(&mut tx, head, expected).await?;
        let original: Option<Value> = sqlx::query_scalar(
            "SELECT schedule FROM platform_retail_standard_revisions WHERE id=$1 AND head_id=$2",
        )
        .bind(input.baseline_revision)
        .bind(head)
        .fetch_optional(&mut *tx)
        .await?;
        let original: RetailSchedule =
            serde_json::from_value(original.ok_or(StoreError::Conflict)?)
                .map_err(|_| StoreError::InvalidPrice)?;
        input.schedule.validate_discount_from(&original)?;
        if let Some(customer) = input.customer_organization_id {
            let exists: bool =
                sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM organizations WHERE id=$1)")
                    .bind(customer)
                    .fetch_one(&mut *tx)
                    .await?;
            if !exists {
                return Err(StoreError::Conflict);
            }
        }
        let overlaps:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM platform_retail_promotions p LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id=p.id WHERE p.head_id=$1 AND p.customer_organization_id IS NOT DISTINCT FROM $2 AND p.effective_from<LEAST(p.effective_until,COALESCE(r.effective_until,p.effective_until)) AND $3<LEAST(p.effective_until,COALESCE(r.effective_until,p.effective_until)) AND p.effective_from<$4)")
            .bind(head).bind(input.customer_organization_id).bind(from).bind(until).fetch_one(&mut *tx).await?;
        if overlaps {
            return Err(StoreError::Conflict);
        }
        let revision = change(
            &mut tx,
            head,
            next,
            Change {
                action: "promotion_published",
                key: input.idempotency_key,
                intent,
                reason: &input.reason,
                actor,
            },
        )
        .await?;
        sqlx::query("INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(revision).bind(head).bind(input.baseline_revision).bind(input.customer_organization_id).bind(from).bind(until).bind(json!(input.schedule)).execute(&mut *tx).await?;
        sqlx::query("UPDATE platform_retail_price_heads SET version=$2 WHERE id=$1")
            .bind(head)
            .bind(next)
            .execute(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(json!({"price_id":head,"revision":revision,"version":next.to_string()}))
    }

    pub async fn retire_retail_promotion(
        &self,
        head: Uuid,
        promotion: Uuid,
        mut input: RetailPromotionRetirement,
        actor: OperatorAuditActor,
    ) -> Result<Value, StoreError> {
        reason(&input.reason)?;
        let until = integer(&input.effective_until, 253402300799)?;
        let expected = integer(&input.expected_version, i64::MAX - 1)?;
        input.effective_until = until.to_string();
        input.expected_version = expected.to_string();
        let intent = json!({"action":"promotion_retired","price_id":head,"promotion_id":promotion,"input":input});
        let mut tx = self.begin_bounded_recording().await?;
        lock_key(&mut tx, input.idempotency_key).await?;
        if let Some(result) = retry(&mut tx, input.idempotency_key, &intent).await? {
            crate::commit_tx(tx).await?;
            return Ok(result);
        }
        let next = lock_version(&mut tx, head, expected).await?;
        let allowed:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM platform_retail_promotions p WHERE id=$1 AND head_id=$2 AND effective_until>=$3 AND NOT EXISTS(SELECT 1 FROM platform_retail_promotion_retirements WHERE promotion_id=p.id))")
            .bind(promotion).bind(head).bind(until).fetch_one(&mut *tx).await?;
        if !allowed {
            return Err(StoreError::Conflict);
        }
        let revision = change(
            &mut tx,
            head,
            next,
            Change {
                action: "promotion_retired",
                key: input.idempotency_key,
                intent,
                reason: &input.reason,
                actor,
            },
        )
        .await?;
        sqlx::query("INSERT INTO platform_retail_promotion_retirements(id,head_id,promotion_id,effective_until) VALUES($1,$2,$3,$4)")
            .bind(revision).bind(head).bind(promotion).bind(until).execute(&mut *tx).await?;
        sqlx::query("UPDATE platform_retail_price_heads SET version=$2 WHERE id=$1")
            .bind(head)
            .bind(next)
            .execute(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(json!({"price_id":head,"revision":revision,"version":next.to_string()}))
    }

    /// Single-snapshot read of all platform standard prices paired with one customer's
    /// persisted commercial agreements and effective active/scheduled promotions (BD1 .139).
    pub async fn platform_customer_pricing(
        &self,
        customer: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let org_name: Option<String> =
            sqlx::query_scalar("SELECT name FROM organizations WHERE id=$1")
                .bind(customer)
                .fetch_optional(&mut *snapshot)
                .await?;
        let Some(organization_name) = org_name else {
            crate::commit_tx(snapshot).await?;
            return Ok(None);
        };
        let as_of: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *snapshot)
                .await?;

        #[derive(sqlx::FromRow)]
        struct HeadRow {
            price_id: Uuid,
            model_alias: String,
            currency: String,
            version: i64,
            revision: Uuid,
            published_at: String,
            standard_schedule: Value,
        }
        let heads: Vec<HeadRow> = sqlx::query_as(
            "SELECT h.id AS price_id,
                    h.model_alias,
                    h.currency,
                    h.version,
                    s.id AS revision,
                    to_char(sc.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS published_at,
                    s.schedule AS standard_schedule
             FROM platform_retail_price_heads h
             JOIN platform_retail_standard_revisions s ON s.id = h.current_revision
             JOIN platform_retail_price_changes sc ON sc.id = s.id
             WHERE h.current_revision IS NOT NULL
             ORDER BY h.model_alias ASC, h.currency ASC, h.rate_kind ASC, h.id ASC",
        )
        .fetch_all(&mut *snapshot)
        .await?;

        let all_agreements: Vec<PersistedCustomerAgreement> = sqlx::query_as(
            "SELECT id,
                    head_id,
                    baseline_revision,
                    schedule,
                    effective_from,
                    effective_until,
                    priority,
                    reason,
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS created_at
             FROM platform_customer_pricing_agreements
             WHERE customer_organization_id = $1
               AND status = 'active'
               AND effective_from < effective_until
               AND effective_until > $2
             ORDER BY priority ASC, effective_from ASC, id ASC",
        )
        .bind(customer)
        .bind(as_of)
        .fetch_all(&mut *snapshot)
        .await?;

        let mut by_head: std::collections::HashMap<Uuid, Vec<PersistedCustomerAgreement>> =
            std::collections::HashMap::new();
        for agreement in all_agreements {
            by_head.entry(agreement.head_id).or_default().push(agreement);
        }

        let mut items = Vec::with_capacity(heads.len());
        for head in heads {
            let head_agreements = by_head.remove(&head.price_id).unwrap_or_default();
            let current_active = head_agreements
                .iter()
                .filter(|a| a.effective_from <= as_of && a.effective_until > as_of)
                .max_by(|l, r| l.priority.cmp(&r.priority).then(l.id.cmp(&r.id)));
            let mut scheduled: Vec<&PersistedCustomerAgreement> = head_agreements
                .iter()
                .filter(|a| a.effective_from > as_of)
                .collect();
            scheduled.sort_by(|l, r| {
                l.effective_from
                    .cmp(&r.effective_from)
                    .then(r.priority.cmp(&l.priority))
            });
            let active_doc = current_active
                .or_else(|| scheduled.first().copied())
                .map(|a| agreement_to_json(a, &head_agreements, &head.standard_schedule, as_of));
            let upcoming_doc = scheduled
                .first()
                .copied()
                .map(|a| agreement_to_json(a, &head_agreements, &head.standard_schedule, as_of));
            let scheduled_docs: Vec<Value> = scheduled
                .iter()
                .map(|a| agreement_to_json(a, &head_agreements, &head.standard_schedule, as_of))
                .collect();
            let agreement_docs: Vec<Value> = head_agreements
                .iter()
                .map(|a| agreement_to_json(a, &head_agreements, &head.standard_schedule, as_of))
                .collect();

            items.push(json!({
                "price_id": head.price_id,
                "model_alias": head.model_alias,
                "currency": head.currency,
                "version": head.version.to_string(),
                "revision": head.revision,
                "published_at": head.published_at,
                "standard_schedule": head.standard_schedule,
                "active_promotion": active_doc,
                "upcoming_promotion": upcoming_doc,
                "scheduled_promotions": scheduled_docs,
                "agreements": agreement_docs,
            }));
        }

        crate::commit_tx(snapshot).await?;
        Ok(Some(json!({
            "organization_id": customer,
            "organization_name": organization_name,
            "as_of": as_of.to_string(),
            "items": items,
        })))
    }

    /// Atomically set or reset customer-specific discounts for one or more standard prices
    /// in a single transaction. Existing active/scheduled customer rules on each targeted
    /// model are cleanly retired before publishing the replacement rule.
    pub async fn set_platform_customer_pricing(
        &self,
        customer: Uuid,
        mut items: Vec<CustomerPricingItemInput>,
        actor: OperatorAuditActor,
    ) -> Result<Option<Value>, StoreError> {
        if items.is_empty() || items.len() > 200 {
            return Err(StoreError::InvalidPrice);
        }
        items.sort_by_key(|item| item.price_id);
        for pair in items.windows(2) {
            if pair[0].price_id == pair[1].price_id {
                return Err(StoreError::InvalidPrice);
            }
        }
        let mut tx = self.begin_bounded_recording().await?;
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM organizations WHERE id=$1)")
                .bind(customer)
                .fetch_one(&mut *tx)
                .await?;
        if !exists {
            crate::commit_tx(tx).await?;
            return Ok(None);
        }
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&mut *tx)
                .await?;

        let mut updated = Vec::with_capacity(items.len());
        for item in items {
            let head_row: Option<(i64, Option<Uuid>)> = sqlx::query_as(
                "SELECT version, current_revision FROM platform_retail_price_heads WHERE id=$1 FOR NO KEY UPDATE",
            )
            .bind(item.price_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((mut version, Some(current_revision))) = head_row else {
                crate::commit_tx(tx).await?;
                return Ok(None);
            };
            if let Some(expected_version) = item.expected_version
                && expected_version != version
            {
                return Err(StoreError::Conflict);
            }
            let standard_value: Value = sqlx::query_scalar(
                "SELECT schedule FROM platform_retail_standard_revisions WHERE id=$1",
            )
            .bind(current_revision)
            .fetch_one(&mut *tx)
            .await?;
            let standard: RetailSchedule =
                serde_json::from_value(standard_value).map_err(|_| StoreError::InvalidPrice)?;

            let is_reset = item.schedule.is_none();
            let replacement_schedule: Option<RetailSchedule> =
                if let Some(mut explicit) = item.schedule {
                    explicit.canonicalize()?;
                    explicit.validate_discount_from(&standard)?;
                    Some(explicit)
                } else {
                    None
                };

            // AU1 .123/.124 & AY1 .134 (363): Never invent a 5-year default promotion period.
            // Require explicit `effective_until` or `valid_seconds`, and support explicit future
            // `effective_from` without cancelling a currently active non-overlapping period.
            let start: i64 = if replacement_schedule.is_some() {
                if let Some(explicit_from) = item.effective_from {
                    if explicit_from < now.saturating_sub(60) || explicit_from > 253_402_300_798 {
                        return Err(StoreError::InvalidPrice);
                    }
                    explicit_from.max(now)
                } else {
                    now
                }
            } else {
                now
            };
            let until: Option<i64> = if replacement_schedule.is_some() {
                if let Some(explicit_until) = item.effective_until {
                    if explicit_until <= start || explicit_until > 253_402_300_799 {
                        return Err(StoreError::InvalidPrice);
                    }
                    Some(explicit_until)
                } else if let Some(valid_seconds) = item.valid_seconds {
                    if !(60..=3_153_600_000).contains(&valid_seconds) {
                        return Err(StoreError::InvalidPrice);
                    }
                    let computed = start
                        .checked_add(valid_seconds)
                        .filter(|v| *v <= 253_402_300_799)
                        .ok_or(StoreError::InvalidPrice)?;
                    Some(computed)
                } else {
                    return Err(StoreError::InvalidPrice);
                }
            } else {
                None
            };

            let default_reason = if is_reset {
                "Reset to platform standard price".to_owned()
            } else {
                "Custom customer price".to_owned()
            };
            let note = item
                .reason
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&default_reason)
                .to_owned();
            reason(&note)?;

            // BD1 .139 (380–383): Mutate persisted negotiated agreements first, then materialize
            // the gap-free effective timeline into immutable `platform_retail_promotions` slices
            // while leaving already-matching untouched slices unretired!
            let mut active_revision: Option<Uuid> = None;

            if let Some(target_agreement_id) = item.cancel_promotion_id {
                let target: Option<(Uuid, i64, i64)> = sqlx::query_as(
                    "SELECT id, effective_from, effective_until
                     FROM platform_customer_pricing_agreements
                     WHERE id = $1
                       AND head_id = $2
                       AND customer_organization_id = $3
                       AND status = 'active'
                       AND effective_until > $4
                     FOR UPDATE",
                )
                .bind(target_agreement_id)
                .bind(item.price_id)
                .bind(customer)
                .bind(now)
                .fetch_optional(&mut *tx)
                .await?;
                let Some((aid, afrom, _auntil)) = target else {
                    return Err(StoreError::Conflict);
                };
                if item.require_scheduled && afrom <= now {
                    return Err(StoreError::Conflict);
                }
                sqlx::query(
                    "UPDATE platform_customer_pricing_agreements
                     SET status = 'cancelled',
                         cancelled_at_epoch = $2,
                         updated_at = clock_timestamp()
                     WHERE id = $1",
                )
                .bind(aid)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            } else if is_reset {
                // Active restoration terminates ONLY currently active agreements (`effective_from <= now`),
                // leaving future scheduled agreements completely untouched and never resurrecting
                // previously cancelled agreements.
                sqlx::query(
                    "UPDATE platform_customer_pricing_agreements
                     SET status = 'cancelled',
                         cancelled_at_epoch = $3,
                         updated_at = clock_timestamp()
                     WHERE head_id = $1
                       AND customer_organization_id = $2
                       AND status = 'active'
                       AND effective_from <= $3
                       AND effective_until > $3",
                )
                .bind(item.price_id)
                .bind(customer)
                .bind(now)
                .execute(&mut *tx)
                .await?;
            } else if let (Some(schedule), Some(target_until)) = (replacement_schedule, until) {
                let schedule_json = json!(schedule);
                let new_agreement_id = Uuid::new_v4();
                let next_priority: i64 = if let Some(replace_id) = item.replace_agreement_id {
                    let existing_prio: Option<i64> = sqlx::query_scalar(
                        "SELECT priority
                         FROM platform_customer_pricing_agreements
                         WHERE id = $1
                           AND head_id = $2
                           AND customer_organization_id = $3
                           AND status = 'active'
                           AND effective_until > $4
                         FOR UPDATE",
                    )
                    .bind(replace_id)
                    .bind(item.price_id)
                    .bind(customer)
                    .bind(now)
                    .fetch_optional(&mut *tx)
                    .await?;
                    let Some(preserved_priority) = existing_prio else {
                        return Err(StoreError::Conflict);
                    };
                    sqlx::query(
                        "UPDATE platform_customer_pricing_agreements
                         SET status = 'superseded',
                             updated_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(replace_id)
                    .execute(&mut *tx)
                    .await?;
                    // Supersede any other equal/lower-priority agreement completely covered by [start, target_until).
                    sqlx::query(
                        "UPDATE platform_customer_pricing_agreements
                         SET status = 'superseded',
                             updated_at = clock_timestamp()
                         WHERE head_id = $1
                           AND customer_organization_id = $2
                           AND status = 'active'
                           AND priority <= $3
                           AND GREATEST(effective_from, $4) >= $5
                           AND effective_until <= $6",
                    )
                    .bind(item.price_id)
                    .bind(customer)
                    .bind(preserved_priority)
                    .bind(now)
                    .bind(start)
                    .bind(target_until)
                    .execute(&mut *tx)
                    .await?;
                    preserved_priority
                } else {
                    // Supersede ONLY agreements whose remaining effective window is completely
                    // covered by `[start, target_until)`. Continuing longer underlying agreements
                    // (e.g. ongoing 90% when adding a temporary January 80% override) stay intact
                    // underneath at their lower priority!
                    sqlx::query(
                        "UPDATE platform_customer_pricing_agreements
                         SET status = 'superseded',
                             updated_at = clock_timestamp()
                         WHERE head_id = $1
                           AND customer_organization_id = $2
                           AND status = 'active'
                           AND effective_until > $3
                           AND GREATEST(effective_from, $3) >= $4
                           AND effective_until <= $5",
                    )
                    .bind(item.price_id)
                    .bind(customer)
                    .bind(now)
                    .bind(start)
                    .bind(target_until)
                    .execute(&mut *tx)
                    .await?;
                    let max_prio: i64 = sqlx::query_scalar(
                        "SELECT COALESCE(MAX(priority), 0)
                         FROM platform_customer_pricing_agreements
                         WHERE head_id = $1
                           AND customer_organization_id = $2",
                    )
                    .bind(item.price_id)
                    .bind(customer)
                    .fetch_one(&mut *tx)
                    .await?;
                    max_prio.checked_add(1).ok_or(StoreError::Conflict)?
                };

                sqlx::query(
                    "INSERT INTO platform_customer_pricing_agreements (
                        id, head_id, customer_organization_id, baseline_revision,
                        schedule, effective_from, effective_until, priority, reason, status
                     ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'active')",
                )
                .bind(new_agreement_id)
                .bind(item.price_id)
                .bind(customer)
                .bind(current_revision)
                .bind(schedule_json)
                .bind(start)
                .bind(target_until)
                .bind(next_priority)
                .bind(&note)
                .execute(&mut *tx)
                .await?;
                active_revision = Some(new_agreement_id);
            }

            // Reload remaining active agreements and synchronize effective billing slices in
            // `platform_retail_promotions` atomically (leaving matching untouched slices unretired!).
            let remaining_agreements: Vec<PersistedCustomerAgreement> = sqlx::query_as(
                "SELECT id,
                        head_id,
                        baseline_revision,
                        schedule,
                        effective_from,
                        effective_until,
                        priority,
                        reason,
                        to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS created_at
                 FROM platform_customer_pricing_agreements
                 WHERE head_id = $1
                   AND customer_organization_id = $2
                   AND status = 'active'
                   AND effective_from < effective_until
                   AND effective_until > $3
                 ORDER BY priority ASC, effective_from ASC, id ASC",
            )
            .bind(item.price_id)
            .bind(customer)
            .bind(now)
            .fetch_all(&mut *tx)
            .await?;

            let desired_slices = materialize_effective_timeline(&remaining_agreements, now);

            #[allow(clippy::type_complexity)]
            let existing_promos: Vec<(Uuid, i64, i64, Uuid, Value, bool)> = sqlx::query_as(
                "SELECT p.id,
                        p.effective_from,
                        LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)),
                        p.baseline_revision,
                        p.schedule,
                        (r.promotion_id IS NOT NULL)
                 FROM platform_retail_promotions p
                 LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
                 WHERE p.head_id = $1
                   AND p.customer_organization_id = $2
                   AND p.effective_from < LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until))
                   AND LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)) > $3
                 ORDER BY p.effective_from ASC, p.id ASC",
            )
            .bind(item.price_id)
            .bind(customer)
            .bind(now)
            .fetch_all(&mut *tx)
            .await?;

            let mut matched_desired = vec![false; desired_slices.len()];
            let mut to_retire: Vec<(Uuid, i64, i64)> = Vec::new();
            for (promo_id, promo_from, promo_until, promo_baseline, promo_schedule, already_retired) in
                existing_promos
            {
                let matching_idx = if !already_retired {
                    desired_slices.iter().enumerate().position(|(idx, s)| {
                        !matched_desired[idx]
                            && s.effective_from == promo_from.max(now)
                            && promo_from <= s.effective_from
                            && s.effective_until == promo_until
                            && s.baseline_revision == promo_baseline
                            && s.schedule == promo_schedule
                    })
                } else {
                    None
                };
                if let Some(idx) = matching_idx {
                    matched_desired[idx] = true;
                } else {
                    if already_retired {
                        return Err(StoreError::Conflict);
                    }
                    to_retire.push((promo_id, promo_from, promo_until));
                }
            }

            for (promo_id, promo_from, promo_until) in to_retire {
                let cutoff = if promo_from >= now {
                    promo_from.min(promo_until)
                } else {
                    now.min(promo_until)
                };
                version = version.checked_add(1).ok_or(StoreError::Conflict)?;
                let retire_reason = if is_reset || item.cancel_promotion_id.is_some() {
                    note.clone()
                } else {
                    let prefix = format!("Replaced: {note}");
                    if prefix.chars().count() <= 500 {
                        prefix
                    } else {
                        note.clone()
                    }
                };
                let key = Uuid::new_v4();
                let intent = json!({
                    "action": "promotion_retired",
                    "price_id": item.price_id,
                    "promotion_id": promo_id,
                    "input": {
                        "effective_until": cutoff.to_string(),
                        "expected_version": (version - 1).to_string(),
                        "idempotency_key": key,
                        "reason": retire_reason,
                    }
                });
                let rev = change(
                    &mut tx,
                    item.price_id,
                    version,
                    Change {
                        action: "promotion_retired",
                        key,
                        intent,
                        reason: &retire_reason,
                        actor,
                    },
                )
                .await?;
                sqlx::query(
                    "INSERT INTO platform_retail_promotion_retirements(id,head_id,promotion_id,effective_until) VALUES($1,$2,$3,$4)",
                )
                .bind(rev)
                .bind(item.price_id)
                .bind(promo_id)
                .bind(cutoff)
                .execute(&mut *tx)
                .await?;
                sqlx::query("UPDATE platform_retail_price_heads SET version=$2 WHERE id=$1")
                    .bind(item.price_id)
                    .bind(version)
                    .execute(&mut *tx)
                    .await?;
            }

            for (idx, slice) in desired_slices.into_iter().enumerate() {
                if matched_desired[idx] || slice.effective_from >= slice.effective_until {
                    continue;
                }
                version = version.checked_add(1).ok_or(StoreError::Conflict)?;
                let key = Uuid::new_v4();
                let intent = json!({
                    "action": "promotion_published",
                    "price_id": item.price_id,
                    "input": {
                        "baseline_revision": slice.baseline_revision,
                        "customer_organization_id": customer,
                        "schedule": slice.schedule,
                        "effective_from": slice.effective_from.to_string(),
                        "effective_until": slice.effective_until.to_string(),
                        "expected_version": (version - 1).to_string(),
                        "idempotency_key": key,
                        "reason": slice.reason,
                    }
                });
                let rev = change(
                    &mut tx,
                    item.price_id,
                    version,
                    Change {
                        action: "promotion_published",
                        key,
                        intent,
                        reason: &slice.reason,
                        actor,
                    },
                )
                .await?;
                sqlx::query(
                    "INSERT INTO platform_retail_promotions(id,head_id,baseline_revision,customer_organization_id,effective_from,effective_until,schedule) VALUES($1,$2,$3,$4,$5,$6,$7)",
                )
                .bind(rev)
                .bind(item.price_id)
                .bind(slice.baseline_revision)
                .bind(customer)
                .bind(slice.effective_from)
                .bind(slice.effective_until)
                .bind(slice.schedule)
                .execute(&mut *tx)
                .await?;
                sqlx::query("UPDATE platform_retail_price_heads SET version=$2 WHERE id=$1")
                    .bind(item.price_id)
                    .bind(version)
                    .execute(&mut *tx)
                    .await?;
            }
            updated.push(json!({
                "price_id": item.price_id,
                "version": version.to_string(),
                "active_revision": active_revision,
            }));
        }

        crate::commit_tx(tx).await?;
        Ok(Some(json!({
            "organization_id": customer,
            "updated": updated,
        })))
    }

    /// Reset one model's customer-specific discount back to platform standard pricing,
    /// or cancel one exact scheduled promotion revision when `promotion_id` is supplied (BA1 .136).
    pub async fn reset_platform_customer_model_pricing(
        &self,
        customer: Uuid,
        price_id: Uuid,
        expected_version: Option<i64>,
        promotion_id: Option<Uuid>,
        require_scheduled: bool,
        actor: OperatorAuditActor,
    ) -> Result<Option<Value>, StoreError> {
        self.set_platform_customer_pricing(
            customer,
            vec![CustomerPricingItemInput {
                price_id,
                schedule: None,
                valid_seconds: None,
                effective_from: None,
                effective_until: None,
                expected_version,
                cancel_promotion_id: promotion_id,
                require_scheduled,
                replace_agreement_id: None,
                reason: Some(if promotion_id.is_some() && require_scheduled {
                    "Cancel scheduled customer promotion".to_owned()
                } else {
                    "Reset to platform standard price".to_owned()
                }),
            }],
            actor,
        )
        .await
    }
}
