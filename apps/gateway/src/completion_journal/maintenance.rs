//! One bounded pass over an existing journal. No HTTP server, admission,
//! migrations, inference credentials or payment workers are initialized.
use super::{Journal, Outcome};
use niu_storage::Store;
use std::{env, error::Error, time::Duration};
use tokio::time::Instant;

#[derive(Default, serde::Serialize)]
struct Report {
    found: usize,
    verified_and_removed: usize,
    unreadable: usize,
    needs_review: usize,
    database_errors: usize,
    cleanup_unconfirmed: usize,
    unprocessed: usize,
}

pub(crate) async fn recover() -> Result<(), Box<dyn Error>> {
    let journal =
        Journal::open(false)?.ok_or("An existing completion journal and key are required")?;
    let url = env::var("NIU_DATABASE_URL").map_err(|_| "NIU_DATABASE_URL is required")?;
    let store = Store::connect_completion_recovery(&url)
        .await
        .map_err(|_| "Cannot verify the existing database and schema for completion recovery")?;

    // Process only the original inventory. A database outage ends this pass
    // instead of spending a reconnect window on every queued receipt.
    let names = std::mem::take(&mut *journal.queue());
    let mut report = Report {
        found: names.len(),
        unprocessed: names.len(),
        ..Report::default()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    for name in names {
        if Instant::now() >= deadline {
            break;
        }
        report.unprocessed -= 1;
        match journal.replay(&store, name).await {
            Outcome::Retired => report.verified_and_removed += 1,
            Outcome::Review => report.needs_review += 1,
            Outcome::Unreadable => report.unreadable += 1,
            Outcome::CleanupUnconfirmed => report.cleanup_unconfirmed += 1,
            Outcome::Retry => {
                report.database_errors += 1;
                break;
            }
        }
    }

    println!("{}", serde_json::to_string(&report)?);
    if report.verified_and_removed != report.found {
        return Err("Completion recovery incomplete. Keep the original journal and key.".into());
    }
    Ok(())
}
