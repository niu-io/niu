use crate::{Store, StoreError};
use serde_json::Value;
use uuid::Uuid;

impl Store {
    pub async fn price_source(&self, id: Uuid) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('kind',kind,'issue',issue,'url',url,'daily',daily,'bps',bps,'revision',revision,'checked',checked,'status',status,'adjustments',adjustments,'quotes',quotes,'failures',failures) FROM provider_price_sources WHERE provider_id=$1").bind(id).fetch_optional(&self.pool).await?)
    }
    pub async fn adjust_price(
        &self,
        id: Uuid,
        revision: i64,
        model: &str,
        digest: &str,
        rule: Option<Value>,
    ) -> Result<bool, StoreError> {
        let changed = sqlx::query("UPDATE provider_price_sources SET
            adjustments=CASE WHEN $5::jsonb IS NULL THEN adjustments - $3::text ELSE jsonb_set(adjustments,ARRAY[$3::text],$5) END,
            revision=revision+1 WHERE provider_id=$1 AND revision=$2 AND quotes->$3::text->>'digest'=$4
            AND status IN ('ready','partial') AND NOT (failures ? $3::text)")
            .bind(id).bind(revision).bind(model).bind(digest).bind(rule).execute(&self.pool).await?;
        Ok(changed.rows_affected() == 1)
    }

    pub async fn price_evidence(
        &self,
        source: &str,
        digest: &str,
    ) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar("SELECT payload_json FROM official_pricing_snapshots WHERE provider_type='google-reference'
           AND source_url=$1 AND source_digest=$2 AND normalization_version IN (1,2) ORDER BY normalization_version DESC LIMIT 1").bind(source).bind(digest).fetch_optional(&self.pool).await?)
    }

    pub async fn configure_prices(
        &self,
        id: Uuid,
        source: (&str, &str),
        daily: bool,
        bps: i32,
        revision: i64,
        sync: bool,
    ) -> Result<bool, StoreError> {
        let result = sqlx::query(
            "INSERT INTO provider_price_sources AS p(provider_id,url,daily,bps,due,status,kind)
             SELECT $1,$2,$3,$4,CASE WHEN $6 OR $3 THEN now() END,CASE WHEN $6 OR $3 THEN 'queued' ELSE 'idle' END,$7
             WHERE ($5=0 OR EXISTS(SELECT 1 FROM provider_price_sources WHERE provider_id=$1 AND revision=$5)) AND EXISTS(SELECT 1 FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR SHARE)
             ON CONFLICT(provider_id) DO UPDATE SET url=$2,kind=$7,daily=$3,bps=$4,revision=p.revision+1,
             issue=NULL,
             adjustments=CASE WHEN (p.kind,p.url)=($7,$2) THEN p.adjustments ELSE '{}' END,
             quotes=CASE WHEN (p.kind,p.url)=($7,$2) THEN p.quotes ELSE '{}' END,
             checked=CASE WHEN (p.kind,p.url)=($7,$2) THEN p.checked END,
             failures=CASE WHEN (p.kind,p.url)=($7,$2) THEN p.failures ELSE '[]' END,
             due=CASE WHEN $6 OR ($3 AND (p.kind,p.url)<>($7,$2)) THEN now() WHEN $3 THEN coalesce(p.due,now()) END,
             status=CASE WHEN $6 OR ($3 AND (p.due IS NULL OR (p.kind,p.url)<>($7,$2))) THEN 'queued' WHEN (p.kind,p.url)<>($7,$2) OR p.status IN ('queued','running') THEN 'idle' ELSE p.status END,
             lease=NULL,expires=NULL WHERE p.revision=$5 AND (p.expires IS NULL OR p.expires<now())")
            .bind(id).bind(source.1).bind(daily).bind(bps).bind(revision).bind(sync).bind(source.0).execute(&self.pool).await?;
        Ok(result.rows_affected() == 1)
    }
    pub async fn claim_prices(
        &self,
        lease: Uuid,
    ) -> Result<Option<(String, String, Value)>, StoreError> {
        Ok(sqlx::query_as("UPDATE provider_price_sources SET lease=$1,expires=now()+interval '90 seconds',status='running'
 WHERE provider_id=(SELECT provider_id FROM provider_price_sources WHERE due<=now() AND (expires IS NULL OR expires<now()) ORDER BY due LIMIT 1 FOR UPDATE SKIP LOCKED) RETURNING kind,url,quotes")
            .bind(lease).fetch_optional(&self.pool).await?)
    }
    pub async fn renew_price_lease(&self, lease: Uuid) -> Result<bool, StoreError> {
        let result = sqlx::query(
            "UPDATE provider_price_sources SET expires=now()+interval '90 seconds'
             WHERE lease=$1 AND expires>now() AND status='running'",
        )
        .bind(lease)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn release_prices(&self, lease: Uuid) -> Result<(), StoreError> {
        sqlx::query("UPDATE provider_price_sources SET lease=NULL,expires=NULL,status='queued' WHERE lease=$1").bind(lease).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn finish_prices(
        &self,
        lease: Uuid,
        quotes: Value,
        failures: Value,
        status: &str,
        issue: Option<&str>,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE provider_price_sources SET revision=revision+1, quotes=$2, failures=$3,status=$4,issue=$5,checked=now(),lease=NULL,expires=NULL,due=CASE WHEN daily THEN now()+interval '1 day' END WHERE lease=$1 AND expires>now()")
            .bind(lease).bind(quotes).bind(failures).bind(status).bind(issue).execute(&self.pool).await?;
        Ok(())
    }
}
