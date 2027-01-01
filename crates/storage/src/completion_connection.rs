//! Reconnect only while opening a connection for a gateway receipt.
//! Nothing here may issue a receipt update, post a ledger entry or commit.
use crate::{Store, StoreError};
use sqlx::{Postgres, Transaction, pool::PoolConnection};
use std::{future::Future, time::Duration};
use tokio::time::{Instant, sleep, timeout_at};
use uuid::Uuid;

const CONNECT_WINDOW: Duration = Duration::from_secs(16);

impl Store {
    /// Give the initial receipt and every individual fallback in this batch
    /// one reconnect window. A stalled pool must not cost another full window
    /// per record. Admissions and ledger writes never consult this deadline.
    pub fn for_completion_batch(&self) -> Self {
        Self {
            completion_connect_deadline: Some(Instant::now() + CONNECT_WINDOW),
            ..self.clone()
        }
    }

    pub(crate) async fn begin_completion_recording(
        &self,
        attempt: Uuid,
    ) -> Result<Transaction<'static, Postgres>, StoreError> {
        // begin_bounded_recording rolls back an orphaned transaction if the
        // receiver goes away during BEGIN. The first UPDATE stays in the caller.
        open(self.completion_connect_deadline, attempt, || {
            self.begin_bounded_recording()
        })
        .await
    }

    pub(crate) async fn completion_id_connection(
        &self,
        attempt: Uuid,
    ) -> Result<PoolConnection<Postgres>, StoreError> {
        open(self.completion_connect_deadline, attempt, || async {
            Ok(self.pool.acquire().await?)
        })
        .await
    }
}

fn transient(error: &StoreError) -> bool {
    match error {
        StoreError::Database(sqlx::Error::PoolTimedOut) => true,
        StoreError::Database(sqlx::Error::Io(e)) => matches!(
            e.kind(),
            std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::UnexpectedEof
        ),
        // SQLx 0.8.6 reads the SSLRequest response into a zeroed byte.
        // An EOF during startup can surface as this precise protocol error.
        // Reconnect with identical TLS options. Never accept the bad handshake.
        StoreError::Database(sqlx::Error::Protocol(reason)) => {
            // The driver's err_protocol! macro appends the module and line.
            let description = reason
                .split_once(" (sqlx_postgres::connection::tls:")
                .map_or(reason.as_str(), |(description, _)| description);
            description == "unexpected response from SSLRequest: 0x00"
        }
        StoreError::Database(sqlx::Error::Database(e)) => matches!(
            e.code().as_deref(),
            Some("08000" | "08001" | "08003" | "08006" | "53300" | "57P01" | "57P02" | "57P03")
        ),
        _ => false,
    }
}

async fn open<T, F: Future<Output = Result<T, StoreError>>>(
    batch_deadline: Option<Instant>,
    attempt: Uuid,
    mut connect: impl FnMut() -> F,
) -> Result<T, StoreError> {
    let now = Instant::now();
    let deadline = batch_deadline.unwrap_or(now + CONNECT_WINDOW);
    // If other work used the window, allow one short initial acquisition on a
    // healthy pool without allocating another retry budget for a late fallback.
    let mut until = deadline.max(now + Duration::from_millis(250));
    let jitter = u64::from(attempt.as_bytes()[15] % 64);
    let mut delay_ms = 100;
    loop {
        let result = timeout_at(until, connect())
            .await
            .map_err(|_| StoreError::Database(sqlx::Error::PoolTimedOut))?;
        let Err(error) = result else { return result };
        let wait = Duration::from_millis(delay_ms + jitter);
        if !transient(&error) || Instant::now() + wait >= deadline {
            return Err(error);
        }
        sleep(wait).await;
        if Instant::now() >= deadline {
            return Err(error);
        }
        delay_ms = (2 * delay_ms).min(2_000);
        until = deadline;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::Error;
    use std::{future::ready, io::ErrorKind};

    #[test]
    fn recognize_only_connection_failures_before_receipt_writes() {
        assert!(transient(&Error::PoolTimedOut.into()));
        assert!(transient(
            &Error::Io(ErrorKind::ConnectionReset.into()).into()
        ));
        assert!(transient(
            &Error::Protocol("unexpected response from SSLRequest: 0x00".into()).into()
        ));
        assert!(transient(
            &Error::Protocol(
                "unexpected response from SSLRequest: 0x00 (sqlx_postgres::connection::tls:95)"
                    .into()
            )
            .into()
        ));
        for error in [
            Error::Protocol(
                "unexpected response from SSLRequest: 0x00 (another::module:95)".into(),
            )
            .into(),
            Error::Protocol("unexpected response from SSLRequest: 0x45".into()).into(),
            Error::Io(ErrorKind::PermissionDenied.into()).into(),
            Error::PoolClosed.into(),
            Error::WorkerCrashed.into(),
            StoreError::InvalidUsage,
            StoreError::Conflict,
        ] {
            assert!(!transient(&error));
        }
    }

    #[tokio::test]
    async fn late_fallback_and_non_transient_errors_do_not_restart_the_window() {
        for expired in [false, true] {
            let mut calls = 0;
            let deadline = expired.then(Instant::now);
            let result: Result<(), StoreError> = open(deadline, Uuid::nil(), || {
                calls += 1;
                ready(Err(if expired {
                    Error::PoolTimedOut.into()
                } else {
                    Error::PoolClosed.into()
                }))
            })
            .await;
            assert!(result.is_err());
            assert_eq!(calls, 1);
        }
    }

    #[sqlx::test]
    #[ignore = "requires PostgreSQL"]
    async fn pool_pressure_reopens_a_bounded_transaction(pool: sqlx::PgPool) {
        use sqlx::postgres::PgPoolOptions;
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_millis(100))
            .connect_with(pool.connect_options().as_ref().clone())
            .await
            .unwrap();
        let store = Store::from_pool(pool.clone());
        let blocked = pool.acquire().await.unwrap();
        let batch = store.for_completion_batch();
        let opening = batch.begin_completion_recording(Uuid::new_v4());
        tokio::pin!(opening);
        assert!(
            tokio::time::timeout(Duration::from_millis(175), &mut opening)
                .await
                .is_err()
        );
        drop(blocked);
        let mut tx = opening.await.unwrap();
        let lock: String = sqlx::query_scalar("SHOW lock_timeout")
            .fetch_one(&mut *tx)
            .await
            .unwrap();
        assert_eq!(lock, "250ms");
        crate::rollback_tx(tx).await.unwrap();
        assert!(store.completion_connect_deadline.is_none());
        pool.close().await;
        assert!(matches!(
            store.completion_id_connection(Uuid::new_v4()).await,
            Err(StoreError::Database(Error::PoolClosed))
        ));
    }
}
