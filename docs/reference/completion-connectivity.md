# Gateway receipts during a database interruption

The gateway may have a valid Provider answer while PostgreSQL is restarting.
Keep the Niu attempt ID from the response. Check `GET /v1/generations/{id}`
after recovery before sending another inference request. A second inference
request can incur a separate charge. If the Provider ID was saved, the same
key can also use it with `GET /v1/generation?id=...`.

## Delivering an answer

The gateway normally waits for the tracked completion task so it can include
the settled customer cost in a buffered answer. After four seconds waiting on
that task, delivery can continue while the task finishes. If more than 4,096
diagnostic tasks are tracked at the check, the gateway keeps waiting to apply
backpressure. Queueing, network I/O, output processing and optional lookups
have separate timing. Four seconds is not an end-to-end latency guarantee.

Completion tracking survives an HTTP disconnect. The gateway waits on a
[Tokio task handle](https://docs.rs/tokio/1.53.1/tokio/task/struct.JoinHandle.html)
and keeps the underlying task registered for shutdown. It does not cancel a
receipt transaction when the response wait expires.

Buffered answers omit an unconfirmed cost. Chat and Responses streams can
show an amount computed from a pinned customer tariff and verified usage.
Tariff lookups for response decoration have a 150 ms budget. The optional
route health update on success has a 250 ms budget and requires saved execution
evidence. A missing cost, an ID or an HTTP status alone cannot settle a charge.

## Reconnecting before a write

- Each completion batch shares a 16-second connection window across its
  original recording transaction and individual fallbacks. A late fallback
  still gets one initial opening attempt of up to 250 ms when the remaining
  budget is shorter. Separate scoped ID writes get their own window.
- Only the pool acquisition or the bounded transaction opening runs inside
  this loop. Backoff starts at 100 ms and doubles to two seconds, plus up
  to 63 ms of jitter per attempt ID. Waiting holds no open transaction.
- The gateway recognizes pool timeouts, selected connection I/O failures,
  [PostgreSQL states](https://www.postgresql.org/docs/17/errcodes-appendix.html)
  `08000`, `08001`, `08003`, `08006`, `53300`, `57P01`, `57P02` and `57P03`,
  and the specific zero-byte SSLRequest response that
  [SQLx 0.8.6](https://raw.githubusercontent.com/launchbadge/sqlx/v0.8.6/sqlx-postgres/src/connection/tls.rs)
  can report on an early disconnect. Every new connection uses the same
  TLS and authentication settings. Other protocol errors, certificate
  failures, permission errors and a closed pool end the loop.
- Receipt SQL, balance changes, ledger postings and commit acknowledgements
  stay outside this loop. It never reissues inference. Existing scoped
  completion fallback and [financial recovery](financial-recovery-coordination.md)
  retain their own evidence checks.

## What remains unresolved

The reconnect window protects observations in memory. A prolonged outage or
process loss before durable recording can still leave a dispatched attempt
with a pending hold. Check its execution, usage and ledger entries against
independent Provider records. Never infer zero usage, bill from a reservation
or release an uncertain hold solely because the request finished or timed out.
An ambiguous commit requires reconciliation against durable records. The
connection window cannot recover evidence lost before the database received it.
