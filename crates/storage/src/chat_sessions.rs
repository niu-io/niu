use crate::{Store, StoreError, TenantScope};
use serde_json::Value;
use uuid::Uuid;

// Bound saved JSON materialization before payloads cross the database connection.
const CHAT_HISTORY_PAYLOAD_BYTES: i64 = 32 * 1024 * 1024;
const MAX_CHAT_UNSENT_DRAFTS_PER_OWNER: i64 = 50;

/// One server-backed unsent composer draft scoped to a single workspace and owner (BC1 .138 / BH1 .145).
#[derive(Debug, Clone, serde::Serialize, sqlx::FromRow)]
pub struct ChatUnsentDraft {
    pub id: Uuid,
    pub reference: String,
    pub session_id: Option<Uuid>,
    pub payload: Value,
    pub revision: i64,
    pub created_at: String,
    pub updated_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatDraftDeleteOutcome {
    Deleted,
    RevisionMismatch,
}

/// Compatibility writes require an unguarded record; guarded clients require creation
/// or the exact revision returned by a direct read. Revisions are never reused.
#[derive(Clone, Copy)]
pub enum ChatWriteCondition {
    Any,
    Missing,
    Revision(i64),
}

fn visit_results(payload: &mut Value, mut visit: impl FnMut(&mut Value)) {
    if let Some(results) = payload.get_mut("results").and_then(Value::as_array_mut) {
        for result in results {
            visit(result);
        }
    }
    if let Some(turns) = payload.get_mut("turns").and_then(Value::as_array_mut) {
        for turn in turns {
            if let Some(results) = turn.get_mut("results").and_then(Value::as_array_mut) {
                for result in results {
                    visit(result);
                }
            }
        }
    }
}

impl Store {
    pub async fn chat_draft(
        &self,
        scope: TenantScope,
        owner: &str,
    ) -> Result<(Option<Value>, i64), StoreError> {
        Ok(sqlx::query_as("SELECT payload,revision FROM chat_drafts WHERE organization_id=$1 AND project_id=$2 AND owner=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner)
            .fetch_optional(&self.pool).await?.unwrap_or((None,0)))
    }

    /// List all non-expired unsent composer drafts for this authorized workspace and owner,
    /// ordered most-recently-updated first (BC1 .138).
    pub async fn list_chat_unsent_drafts(
        &self,
        scope: TenantScope,
        owner: &str,
    ) -> Result<Vec<ChatUnsentDraft>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let rows: Vec<ChatUnsentDraft> = sqlx::query_as(
            "SELECT id,
                    reference,
                    session_id,
                    payload,
                    revision,
                    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS created_at,
                    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS updated_at,
                    to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS expires_at
             FROM chat_unsent_drafts
             WHERE organization_id = $1
               AND project_id = $2
               AND owner = $3
               AND expires_at > statement_timestamp()
             ORDER BY updated_at DESC, id DESC
             LIMIT $4",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .bind(MAX_CHAT_UNSENT_DRAFTS_PER_OWNER)
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;
        Ok(rows)
    }

    /// Create (`expected_revision == 0`) or compare-and-swap update (`expected_revision > 0`)
    /// one distinct unsent composer draft scoped to this workspace and owner (BC1 .138).
    pub async fn save_chat_unsent_draft(
        &self,
        scope: TenantScope,
        owner: &str,
        draft_id: Uuid,
        session_id: Option<Uuid>,
        payload: &Value,
        expected_revision: i64,
    ) -> Result<ChatUnsentDraft, StoreError> {
        if expected_revision < 0 {
            return Err(StoreError::Conflict);
        }
        if !crate::agent_traces::serialized_within_limit(
            payload,
            CHAT_HISTORY_PAYLOAD_BYTES as usize,
        )? {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let mut tx = self.begin_bounded_recording().await?;
        // Purge any expired draft belonging to this owner so expired slots never block active work.
        sqlx::query(
            "DELETE FROM chat_unsent_drafts
             WHERE organization_id = $1
               AND project_id = $2
               AND owner = $3
               AND expires_at <= clock_timestamp()",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .execute(&mut *tx)
        .await?;

        let saved: Option<ChatUnsentDraft> = if expected_revision == 0 {
            let active_count: i64 = sqlx::query_scalar(
                "SELECT count(*)
                 FROM chat_unsent_drafts
                 WHERE organization_id = $1
                   AND project_id = $2
                   AND owner = $3",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(owner)
            .fetch_one(&mut *tx)
            .await?;
            if active_count >= MAX_CHAT_UNSENT_DRAFTS_PER_OWNER {
                return Err(StoreError::ChatHistoryCapacityExceeded);
            }
            sqlx::query_as(
                "INSERT INTO chat_unsent_drafts (
                    id, organization_id, project_id, owner, session_id, payload, revision,
                    created_at, updated_at, expires_at
                 )
                 VALUES (
                    $1, $2, $3, $4, $5, $6, 1,
                    clock_timestamp(), clock_timestamp(), clock_timestamp() + interval '30 days'
                 )
                 ON CONFLICT (id) DO NOTHING
                 RETURNING id,
                           reference,
                           session_id,
                           payload,
                           revision,
                           to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS created_at,
                           to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS updated_at,
                           to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS expires_at",
            )
            .bind(draft_id)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(owner)
            .bind(session_id)
            .bind(payload)
            .fetch_optional(&mut *tx)
            .await?
        } else {
            sqlx::query_as(
                "UPDATE chat_unsent_drafts
                 SET session_id = $5,
                     payload = $6,
                     revision = revision + 1,
                     updated_at = clock_timestamp(),
                     expires_at = clock_timestamp() + interval '30 days'
                 WHERE organization_id = $1
                   AND project_id = $2
                   AND owner = $3
                   AND id = $4
                   AND revision = $7
                 RETURNING id,
                           reference,
                           session_id,
                           payload,
                           revision,
                           to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS created_at,
                           to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS updated_at,
                           to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS expires_at",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(owner)
            .bind(draft_id)
            .bind(session_id)
            .bind(payload)
            .bind(expected_revision)
            .fetch_optional(&mut *tx)
            .await?
        };
        let Some(saved) = saved else {
            return Err(StoreError::Conflict);
        };
        crate::commit_tx(tx).await?;
        Ok(saved)
    }

    /// Delete one exact unsent draft. When `expected_revision` is supplied (such as clearing
    /// a draft consumed by an explicitly sent message), refuses deletion if a newer revision
    /// already exists so concurrent/post-send typing is never erased (BC1 .138).
    pub async fn delete_chat_unsent_draft(
        &self,
        scope: TenantScope,
        owner: &str,
        draft_id: Uuid,
        expected_revision: Option<i64>,
    ) -> Result<ChatDraftDeleteOutcome, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        if let Some(expected) = expected_revision {
            if expected <= 0 {
                return Err(StoreError::Conflict);
            }
            let current_rev: Option<i64> = sqlx::query_scalar(
                "SELECT revision
                 FROM chat_unsent_drafts
                 WHERE organization_id = $1
                   AND project_id = $2
                   AND owner = $3
                   AND id = $4
                 FOR UPDATE",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(owner)
            .bind(draft_id)
            .fetch_optional(&mut *tx)
            .await?;
            match current_rev {
                None => {
                    crate::commit_tx(tx).await?;
                    return Ok(ChatDraftDeleteOutcome::Deleted);
                }
                Some(rev) if rev != expected => {
                    crate::commit_tx(tx).await?;
                    return Ok(ChatDraftDeleteOutcome::RevisionMismatch);
                }
                Some(_) => {
                    sqlx::query(
                        "DELETE FROM chat_unsent_drafts
                         WHERE organization_id = $1
                           AND project_id = $2
                           AND owner = $3
                           AND id = $4
                           AND revision = $5",
                    )
                    .bind(scope.organization_id)
                    .bind(scope.project_id)
                    .bind(owner)
                    .bind(draft_id)
                    .bind(expected)
                    .execute(&mut *tx)
                    .await?;
                    crate::commit_tx(tx).await?;
                    return Ok(ChatDraftDeleteOutcome::Deleted);
                }
            }
        }
        sqlx::query(
            "DELETE FROM chat_unsent_drafts
             WHERE organization_id = $1
               AND project_id = $2
               AND owner = $3
               AND id = $4",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .bind(draft_id)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(ChatDraftDeleteOutcome::Deleted)
    }

    pub async fn purge_expired_chat_unsent_drafts(&self) -> Result<u64, StoreError> {
        self.execute_content_retention(
            "DELETE FROM chat_unsent_drafts
             WHERE id IN (
                 SELECT id
                 FROM chat_unsent_drafts
                 WHERE expires_at <= clock_timestamp()
                 ORDER BY expires_at ASC, id ASC
                 LIMIT 500
                 FOR UPDATE SKIP LOCKED
             )",
        )
        .await
    }

    /// Compare-and-swap prevents another tab from silently replacing a newer draft.
    /// A cleared draft retains its revision so stale writes cannot recreate it.
    pub async fn save_chat_draft(
        &self,
        scope: TenantScope,
        owner: &str,
        payload: Option<&Value>,
        expected_revision: i64,
    ) -> Result<i64, StoreError> {
        if expected_revision < 0 {
            return Err(StoreError::Conflict);
        }
        if let Some(payload) = payload
            && !crate::agent_traces::serialized_within_limit(
                payload,
                CHAT_HISTORY_PAYLOAD_BYTES as usize,
            )?
        {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let revision = sqlx::query_scalar("INSERT INTO chat_drafts(organization_id,project_id,owner,payload) SELECT $1,$2,$3,$4 WHERE $5=0 OR EXISTS(SELECT 1 FROM chat_drafts WHERE organization_id=$1 AND project_id=$2 AND owner=$3) ON CONFLICT(organization_id,project_id,owner) DO UPDATE SET payload=EXCLUDED.payload,revision=chat_drafts.revision+1,updated_at=clock_timestamp() WHERE chat_drafts.revision=$5 RETURNING revision")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(payload).bind(expected_revision)
            .fetch_optional(&self.pool).await?;
        revision.ok_or(StoreError::Conflict)
    }
    /// Check whether an owned conversation exists without loading its JSONB payload.
    pub async fn chat_session_exists(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4)",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .bind(id)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Fetch one durable conversation within its workspace and personal owner.
    pub async fn chat_session(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar("SELECT payload || jsonb_build_object('reference',public_reference) FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(id)
            .fetch_optional(&self.pool).await?)
    }

    pub async fn chat_session_reference(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
    ) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT public_reference FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(id)
            .fetch_optional(&self.pool).await?)
    }

    /// Resolve only within the caller's already authorized workspace and owner.
    pub async fn chat_session_id_by_reference(
        &self,
        scope: TenantScope,
        owner: &str,
        reference: &str,
    ) -> Result<Option<Uuid>, StoreError> {
        Ok(sqlx::query_scalar("SELECT id FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND public_reference=$4")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(reference)
            .fetch_optional(&self.pool).await?)
    }

    /// Read a complete saved conversation and archive state within one bounded
    /// snapshot; saved accounting is replaced by the same ledger projection as
    /// history pages. Direct lookup also reaches conversations outside the list.
    pub async fn chat_session_detail(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let row: Option<(bool, i64, i64, bool, Option<Value>)> = sqlx::query_as(
            "SELECT archived,COALESCE(payload_bytes,octet_length(payload::text)::bigint) AS bytes,write_revision,guarded_writes,CASE WHEN COALESCE(payload_bytes,octet_length(payload::text)::bigint)<=$5 THEN payload || jsonb_build_object('reference',public_reference) END FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .bind(id)
        .bind(CHAT_HISTORY_PAYLOAD_BYTES)
        .fetch_optional(&mut *snapshot)
        .await?;
        let Some((archived, bytes, revision, guarded, payload)) = row else {
            crate::commit_tx(snapshot).await?;
            return Ok(None);
        };
        if bytes > CHAT_HISTORY_PAYLOAD_BYTES {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let payloads = payload.into_iter().collect();
        let mut payloads = Self::hydrate_chat_charges(&mut snapshot, scope, payloads).await?;
        crate::commit_tx(snapshot).await?;
        Ok(payloads
            .pop()
            .map(|data| serde_json::json!({"data":data,"archived":archived,"revision":revision.to_string(),"guardedWrites":guarded})))
    }

    pub async fn delete_chat_session(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "DELETE FROM chat_unsent_drafts
             WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND session_id=$4",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(owner)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(id)
            .execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }
    /// Archive state is separate from client payload and survives later saves.
    pub async fn set_chat_session_archived(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
        archived: bool,
    ) -> Result<bool, StoreError> {
        let result = sqlx::query("UPDATE chat_sessions SET archived=$5,write_revision=nextval('chat_session_write_revisions') WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND id=$4")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(id).bind(archived)
            .execute(&self.pool).await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn chat_sessions(
        &self,
        scope: TenantScope,
        owner: &str,
    ) -> Result<Vec<Value>, StoreError> {
        self.chat_sessions_by_archive(scope, owner, false).await
    }

    pub async fn chat_sessions_by_archive(
        &self,
        scope: TenantScope,
        owner: &str,
        archived: bool,
    ) -> Result<Vec<Value>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let rows: Vec<(Uuid, i64)> = sqlx::query_as("SELECT id,COALESCE(payload_bytes,octet_length(payload::text)::bigint) FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND archived=$4 ORDER BY updated_at DESC,id DESC LIMIT 100")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(archived)
            .fetch_all(&mut *snapshot).await?;
        if rows.iter().map(|(_, bytes)| bytes).sum::<i64>() > CHAT_HISTORY_PAYLOAD_BYTES {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let sessions = Self::load_chat_payloads(
            &mut snapshot,
            scope,
            owner,
            archived,
            rows.into_iter().map(|(id, _)| id).collect(),
        )
        .await?;
        let sessions = Self::hydrate_chat_charges(&mut snapshot, scope, sessions).await?;
        crate::commit_tx(snapshot).await?;
        Ok(sessions)
    }

    /// Seek over recent saved conversations within one personal owner and archive.
    /// The cursor fingerprints its update time; a changed/deleted cursor returns
    /// conflict rather than silently seeking from a different position. New
    /// fingerprints use epoch values, independent of session time zone. Accept
    /// the previous UTC-text fingerprints so existing pages can still continue.
    pub async fn chat_session_page(
        &self,
        scope: TenantScope,
        owner: &str,
        archived: bool,
        after: Option<&str>,
        limit: u16,
    ) -> Result<Value, StoreError> {
        if !(1..=100).contains(&limit) {
            return Err(StoreError::Conflict);
        }
        let parsed = after
            .map(|cursor| {
                let (id, revision) = cursor.split_once(':').ok_or(StoreError::Conflict)?;
                if revision.len() != 64 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(StoreError::Conflict);
                }
                Ok((
                    Uuid::parse_str(id).map_err(|_| StoreError::Conflict)?,
                    revision.to_ascii_lowercase(),
                ))
            })
            .transpose()?;
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let cursor: Option<(Uuid, String)> = if let Some((id, revision)) = parsed {
            let timestamp: String = sqlx::query_scalar("SELECT updated_at::text FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND archived=$4 AND id=$5 AND (encode(sha256(convert_to(extract(epoch FROM updated_at)::text,'UTF8')),'hex')=$6 OR encode(sha256(convert_to((updated_at AT TIME ZONE 'UTC')::text||'+00','UTF8')),'hex')=$6)")
                .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(archived).bind(id).bind(revision)
                .fetch_optional(&mut *snapshot).await?.ok_or(StoreError::Conflict)?;
            Some((id, timestamp))
        } else {
            None
        };
        let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "SELECT id,encode(sha256(convert_to(extract(epoch FROM updated_at)::text,'UTF8')),'hex') AS revision,COALESCE(payload_bytes,octet_length(payload::text)::bigint) AS bytes FROM chat_sessions WHERE organization_id=",
        );
        query
            .push_bind(scope.organization_id)
            .push(" AND project_id=")
            .push_bind(scope.project_id)
            .push(" AND owner=")
            .push_bind(owner)
            .push(" AND archived=")
            .push_bind(archived);
        if let Some((id, timestamp)) = cursor {
            query
                .push(" AND (updated_at,id)<(")
                .push_bind(timestamp)
                .push("::timestamptz,")
                .push_bind(id)
                .push(")");
        }
        query
            .push(" ORDER BY updated_at DESC,id DESC LIMIT ")
            .push_bind(i64::from(limit) + 1);
        let candidates: Vec<(Uuid, String, i64)> =
            query.build_query_as().fetch_all(&mut *snapshot).await?;
        let mut selected = Vec::new();
        let mut bytes = 0_i64;
        for (id, revision, size) in &candidates {
            if selected.len() == usize::from(limit) || bytes + size > CHAT_HISTORY_PAYLOAD_BYTES {
                break;
            }
            bytes += size;
            selected.push((*id, revision));
        }
        if selected.is_empty() && !candidates.is_empty() {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let more = selected.len() < candidates.len();
        let next = if more {
            selected
                .last()
                .map(|(id, revision)| format!("{id}:{revision}"))
        } else {
            None
        };
        let payloads = Self::load_chat_payloads(
            &mut snapshot,
            scope,
            owner,
            archived,
            selected.into_iter().map(|(id, _)| id).collect(),
        )
        .await?;
        let data = Self::hydrate_chat_charges(&mut snapshot, scope, payloads).await?;
        crate::commit_tx(snapshot).await?;
        Ok(serde_json::json!({"data":data,"next_cursor":next}))
    }

    pub(crate) async fn load_chat_payloads(
        connection: &mut sqlx::PgConnection,
        scope: TenantScope,
        owner: &str,
        archived: bool,
        ids: Vec<Uuid>,
    ) -> Result<Vec<Value>, StoreError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_scalar("SELECT payload || jsonb_build_object('reference',public_reference) FROM chat_sessions WHERE organization_id=$1 AND project_id=$2 AND owner=$3 AND archived=$4 AND id=ANY($5) ORDER BY updated_at DESC,id DESC")
            .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(archived).bind(ids)
            .fetch_all(connection).await?)
    }

    pub(crate) async fn hydrate_chat_charges(
        connection: &mut sqlx::PgConnection,
        scope: TenantScope,
        sessions: Vec<Value>,
    ) -> Result<Vec<Value>, StoreError> {
        let (sessions, _) =
            Self::hydrate_chat_charges_and_executions(connection, scope, sessions).await?;
        Ok(sessions)
    }

    pub(crate) async fn hydrate_chat_charges_and_executions(
        connection: &mut sqlx::PgConnection,
        scope: TenantScope,
        mut sessions: Vec<Value>,
    ) -> Result<
        (
            Vec<Value>,
            std::collections::HashMap<(Uuid, String), String>,
        ),
        StoreError,
    > {
        let mut attempts = std::collections::HashSet::new();
        for session in &mut sessions {
            visit_results(session, |result| {
                if let Some(object) = result.as_object_mut() {
                    // Saved browser accounting is not authoritative, including legacy Supplier costs.
                    for field in [
                        "attemptReference",
                        "cashNanos",
                        "apiEquivalentNanos",
                        "currency",
                        "customerChargeNanos",
                        "customerChargeCurrency",
                        "customerChargeStatus",
                        "customerChargeBreakdown",
                    ] {
                        object.remove(field);
                    }
                    if let Some(id) = object
                        .get("attemptId")
                        .and_then(Value::as_str)
                        .and_then(|id| Uuid::parse_str(id).ok())
                    {
                        attempts.insert(id);
                    }
                }
            });
        }
        if attempts.is_empty() {
            return Ok((sessions, std::collections::HashMap::new()));
        }
        let attempt_ids: Vec<Uuid> = attempts.into_iter().collect();
        let rows: Vec<(Uuid, String, String, Value)> = sqlx::query_as(
            "SELECT a.id,o.model_alias,a.execution,jsonb_build_object(\
              'attemptReference',a.public_reference,\
              'customerChargeNanos',c.amount_nanos::text,\
              'customerChargeCurrency',c.currency,\
              'customerChargeStatus',CASE \
                WHEN c.attempt_id IS NOT NULL OR uc.attempt_id IS NOT NULL THEN 'charged' \
                WHEN a.dispatched_at IS NULL OR a.execution='confirmed_not_executed' OR niu_attempt_failed_zero_cost(a.id) THEN 'not_charged' \
                WHEN EXISTS(SELECT 1 FROM personal_attempt_routes personal WHERE personal.attempt_id=a.id) THEN 'owner_funded' \
                WHEN EXISTS(SELECT 1 FROM customer_attempt_tariffs t1 WHERE t1.attempt_id=a.id) \
                  OR EXISTS(SELECT 1 FROM customer_media_attempt_pricing t2 WHERE t2.attempt_id=a.id) \
                  OR EXISTS(SELECT 1 FROM customer_unit_attempt_tariffs t3 WHERE t3.attempt_id=a.id) \
                  OR EXISTS(SELECT 1 FROM customer_unit_media_attempt_tariffs t4 WHERE t4.attempt_id=a.id) THEN 'pending' \
                ELSE 'unpriced' END\
             ) \
             FROM attempts a \
             JOIN operations o ON o.id=a.operation_id AND o.organization_id=a.organization_id AND o.project_id=a.project_id \
             LEFT JOIN customer_activity_charges c ON c.attempt_id=a.id AND c.organization_id=a.organization_id AND c.project_id=a.project_id \
             LEFT JOIN customer_activity_unit_charges uc ON uc.attempt_id=a.id AND uc.organization_id=a.organization_id AND uc.project_id=a.project_id \
             WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=ANY($3)"
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(&attempt_ids)
        .fetch_all(&mut *connection)
        .await?;
        let mut breakdowns =
            Self::load_customer_charge_breakdowns(&mut *connection, scope, &attempt_ids).await?;
        type AttemptChargeEntries =
            std::collections::HashMap<Uuid, Vec<(String, serde_json::Map<String, Value>)>>;
        let mut charges: AttemptChargeEntries =
            std::collections::HashMap::with_capacity(rows.len());
        let mut executions = std::collections::HashMap::with_capacity(rows.len());
        for (id, model, execution, value) in rows {
            executions.insert((id, model.clone()), execution);
            if let Value::Object(mut fields) = value {
                if let Some(breakdown) = breakdowns.remove(&id) {
                    fields.insert("customerChargeBreakdown".to_owned(), breakdown);
                }
                charges.entry(id).or_default().push((model, fields));
            }
        }
        for session in &mut sessions {
            visit_results(session, |result| {
                let id = result
                    .get("attemptId")
                    .and_then(Value::as_str)
                    .and_then(|id| Uuid::parse_str(id).ok());
                let model = result.get("model").and_then(Value::as_str);
                if let (Some(id), Some(model)) = (id, model)
                    && let Some(entries) = charges.get(&id)
                    && let Some((_, fields)) = entries.iter().find(|(m, _)| m == model)
                {
                    let cloned = fields.clone();
                    if let Some(object) = result.as_object_mut() {
                        object.extend(cloned);
                    }
                }
            });
        }
        Ok((sessions, executions))
    }

    pub async fn save_chat_session(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
        payload: &Value,
    ) -> Result<(), StoreError> {
        self.save_chat_session_guarded(scope, owner, id, payload, ChatWriteCondition::Any)
            .await?;
        Ok(())
    }

    /// Apply a content write with an atomic row precondition. No failed
    /// precondition changes payload/archive state; nextval prevents ABA reuse.
    pub async fn save_chat_session_guarded(
        &self,
        scope: TenantScope,
        owner: &str,
        id: Uuid,
        payload: &Value,
        condition: ChatWriteCondition,
    ) -> Result<i64, StoreError> {
        if matches!(condition, ChatWriteCondition::Revision(r) if r <= 0) {
            return Err(StoreError::Conflict);
        }
        if !crate::agent_traces::serialized_within_limit(
            payload,
            CHAT_HISTORY_PAYLOAD_BYTES as usize,
        )? {
            return Err(StoreError::ChatHistoryCapacityExceeded);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let revision = match condition {
            ChatWriteCondition::Any => sqlx::query_scalar("INSERT INTO chat_sessions (id,organization_id,project_id,owner,payload) SELECT $1,$2,$3,$4,$5 WHERE NOT EXISTS(SELECT 1 FROM chat_session_guarded_keys WHERE organization_id=$2 AND project_id=$3 AND owner=$4 AND session_id=$1) ON CONFLICT (organization_id,project_id,owner,id) DO UPDATE SET payload=EXCLUDED.payload,updated_at=clock_timestamp(),write_revision=nextval('chat_session_write_revisions') WHERE NOT chat_sessions.guarded_writes RETURNING write_revision")
                .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(payload)
                .fetch_optional(&mut *tx).await?,
            ChatWriteCondition::Missing => sqlx::query_scalar("INSERT INTO chat_sessions (id,organization_id,project_id,owner,payload,guarded_writes) VALUES ($1,$2,$3,$4,$5,true) ON CONFLICT (organization_id,project_id,owner,id) DO NOTHING RETURNING write_revision")
                .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(payload)
                .fetch_optional(&mut *tx).await?,
            ChatWriteCondition::Revision(expected) => sqlx::query_scalar("UPDATE chat_sessions SET payload=$5,updated_at=clock_timestamp(),write_revision=nextval('chat_session_write_revisions'),guarded_writes=true WHERE id=$1 AND organization_id=$2 AND project_id=$3 AND owner=$4 AND write_revision=$6 RETURNING write_revision")
                .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(payload).bind(expected)
                .fetch_optional(&mut *tx).await?,
        };
        let revision = revision.ok_or(StoreError::Conflict)?;
        if !matches!(condition, ChatWriteCondition::Any) {
            sqlx::query("INSERT INTO chat_session_guarded_keys (organization_id,project_id,owner,session_id) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(scope.organization_id).bind(scope.project_id).bind(owner).bind(id)
                .execute(&mut *tx).await?;
        }
        crate::commit_tx(tx).await?;
        Ok(revision)
    }
}
