use super::*;
use sqlx::PgPool;
use tokio::time::{sleep, timeout};

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn completion_contention_isolated_to_one_attempt(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let scope = store.default_workspace().await.unwrap();
    let mut records = Vec::new();
    for _ in 0..2 {
        let (_, attempt_id) = store
            .prepare_gateway_attempt(scope, "fast", None, "original")
            .await
            .unwrap();
        sqlx::query(
            "UPDATE attempts SET execution='may_have_executed',dispatched_at=now() WHERE id=$1",
        )
        .bind(attempt_id)
        .execute(&pool)
        .await
        .unwrap();
        records.push(GatewayCompletion {
            scope,
            attempt_id,
            usage: Some((12, 5)),
            provider_model: Some("original".into()),
            token_categories: Some(niu_storage::RequestTokenCategories {
                cached_input_tokens: Some(4),
                cache_write_input_tokens: None,
                reasoning_output_tokens: Some(2),
            }),
            finish_reasons: None,
        });
    }
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM attempts WHERE id=$1 FOR UPDATE")
        .bind(records[0].attempt_id)
        .fetch_one(&mut *guard)
        .await
        .unwrap();
    let (blocked, mut pending) = oneshot::channel();
    let (free, ready) = oneshot::channel();
    let batch = vec![(records[0].clone(), blocked), (records[1].clone(), free)];
    let writer = store.clone();
    let task = tokio::spawn(async move {
        persist_completion_batch(&writer, None, batch).await;
    });
    // Keep one lock past the initial group and single-record lock timeouts.
    assert!(
        timeout(Duration::from_secs(3), ready)
            .await
            .unwrap()
            .unwrap()
    );
    sleep(Duration::from_millis(350)).await;
    assert!(matches!(
        pending.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    guard.rollback().await.unwrap();
    assert!(
        timeout(Duration::from_secs(4), pending)
            .await
            .unwrap()
            .unwrap()
    );
    task.await.unwrap();

    // Both observations are replayable. A different observation stays a conflict.
    store.complete_gateway_batch(records.clone()).await.unwrap();
    let mut conflicting = records[0].clone();
    conflicting.usage = Some((12, 7));
    assert!(!persist_one_completion(&store, None, conflicting).await);
    store.complete_gateway_batch(records).await.unwrap();
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn completion_id_survives_a_short_lock_without_replacing_a_saved_id(pool: PgPool) {
    let options = pool
        .connect_options()
        .as_ref()
        .clone()
        .options([("lock_timeout", "75ms")]);
    let writer = Store::from_pool(PgPool::connect_with(options).await.unwrap());
    let scope = writer.default_workspace().await.unwrap();
    let (_, attempt_id) = writer
        .prepare_gateway_attempt(scope, "fast", None, "original")
        .await
        .unwrap();
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM attempts WHERE id=$1 FOR UPDATE")
        .bind(attempt_id)
        .fetch_one(&mut *guard)
        .await
        .unwrap();
    let save = persist_completion_id(&writer, scope, attempt_id, "chatcmpl-original");
    tokio::pin!(save);
    // The session lock timeout should expire while the write is still retryable.
    assert!(
        timeout(Duration::from_millis(180), &mut save)
            .await
            .is_err()
    );
    guard.rollback().await.unwrap();
    timeout(Duration::from_secs(4), save)
        .await
        .unwrap()
        .unwrap();

    persist_completion_id(&writer, scope, attempt_id, "chatcmpl-other")
        .await
        .unwrap();
    let saved: String = sqlx::query_scalar("SELECT completion_id FROM attempts WHERE id=$1")
        .bind(attempt_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, "chatcmpl-original");
}
