# Niu administration design plan

**1 of 30 retained · Current 02 · Reopened after operator review**

Read this plan before resuming. Work only on the first unchecked step. Existing drafts, code and historical reviews are research inputs. They confer no approval.

- `[ ]` means incomplete, unreviewed or rejected.
- `[x]` means the deliverable is complete and the design owner has personally reviewed and approved its quality against the stated criteria. A draft, assignment or release alone never qualifies.
- Update this file immediately after each step, before starting the next one. Under that item record the date, artifact link and revision, review findings, decision, evidence and next step. Update the summary above and the owner's Chinese checklist together. Keep issue ownership and defect status in Beads.
- A failed review stops progression. Record the defect and revision. If new evidence overturns an earlier decision, reopen that item and all dependent approvals. Keep the prior review history. Resume at the earliest affected step.

## 1. Understand the product

- [x] **01 Product definition** — Identify the audience, problem, value over direct access and observable outcome.
  - 2026-12-15 · [Product definition](product-focus.md#administration-product-definition) · e0971244 · **Approved**. Reviewed ownership, direct access, single-source delegation, changes in supply and disputed bills. Included failed and abandoned tasks in the comparison. Measured benefits remain unproven. Next 02.
- [ ] **02 Current experience** — Operate every real administration route, subpage, dialog and critical state. Document actual behavior, failure causes and impact.
  - R2 · 2026-12-16 · Reopened. Earlier reviews missed managing a changing catalog on an existing key. Previous approvals remain historical. The operator requested a complete story review across administration. Review live outcomes including add, edit, retirement, restoration, customer use and charging. No new acceptance is implied.
  - 2026-12-15 · Current experience audit v1 · **Not approved**. Compared observed navigation with the [release route inventory](../../apps/dashboard/app/routes.ts). Empty lists did not establish the behavior of approval and incident workflows. Continue step 02 with populated states and conditional dialogs. Evidence stays private.
  - 2026-12-15 · Current experience audit v2 · **Not approved**. Reviewed populated approval, role change and incident paths on a separate installation of release revision `316af989`. Compared the submitted requests with customer charges and provider obligations. Legacy currency migration, changes to existing media contracts and credit refund states still lack direct observation. Continue step 02. No implementation handoff.
  - 2026-12-15 · Current experience audit v3 · **Not approved**. Reconciled a live request on the isolated installation against a published credit tariff, the customer debit, subsequent restoration and the retained provider obligation. Original-payment refunds, legacy installations with absent or mismatched currency and existing media contract changes remain unobserved. Continue step 02.
  - 2026-12-15 · Current experience audit v4 · **Not approved**. Upgraded isolated installations from `697b9e0f` to `316af989`. Checked currency initialization, converted text prices including cache reads, both sides of media contract changes and a Credits media tariff revision against stored records. The [purchase reversal contract](../architecture/branded-credits.md) records an adjustment without executing a processor transfer. No eligible paid order or independent processor refund evidence was available. Continue step 02. Evidence stays private.
  - 2026-12-15 · v5 · **Approved**. Observed a new simulated purchase, refund preview, submission and reload. Reconciled the original lot, reversal and merchant history. External payment remains unverified. The discrepancy remains open. Next 03.
- [ ] **03 Industry research** — Examine first-party, aggregator and cloud operating models. Retain sources, dates, applicability, tradeoffs and counterexamples.
  - 2026-12-15 · v1 · **Approved**. Compared first-party, cloud and aggregator pricing, discounts and settlement. Retained source records and explicit limits on account applicability. Next 04.
- [ ] **04 User research** — Establish goals, authority, knowledge, frequency and difficulties by role. Distinguish facts from hypotheses.

## 2. Define the requirements

  - 2026-12-15 · v1 · **Approved**. Separated role authority and knowledge, observed friction and unmeasured frequency hypotheses. No interviews claimed. Next 05.
- [ ] **05 Scenarios** — Cover first use, daily operations, business changes, failures, recovery and exit. Define triggers and end states.
  - 2026-12-15 · v1 · **Approved**. Reviewed 19 scenarios from first use to exit, including recovery and observable end states. Next 06.
- [ ] **06 User stories** — State who needs what, in which circumstances, why, and what observable result satisfies each story.
  - 2026-12-15 · v1 · **Approved**. Matched each story with evidence, recovery, and conflicting authority or financial obligations. Next 07.
- [ ] **07 Journeys** — Trace each need to a verified outcome. Account for every action and wait by people, agents and Niu. Expose hidden manual work.
  - 2026-12-15 · v1 · **Approved**. Traced human, delegated and platform actions through waits, interruptions and cross-role handoffs. Next 08.
- [ ] **08 Requirements** — Write the product requirements and justify what is essential, automatic, unnecessary for people or out of scope.

## 3. Design the business behavior

  - 2026-12-15 · v1 · **Approved**. Defined seven requirements groups, delivery priorities, measurable outcomes, failure criteria and frozen scope. Next 09.
- [ ] **09 Concepts** — Explain models, publishers, channels, Provider accounts, credentials, customers and workspaces independently of storage structure.
  - 2026-12-15 · v1 · **Approved**. Separated identity, access, payer and evidence across multiple accounts, workspaces and attempts. Next 10.
- [ ] **10 Supply** — Specify key-only connection, automatic discovery and verification, equivalent sources, duplicate prevention and safe rotation without requiring callers to choose a channel.
  - 2026-12-15 · v1 · **Approved**. Specified key-only onboarding, independently verified bindings, candidate rotation and bounded probes. Next 11.
- [ ] **11 Procurement** — Check each native schedule against original sources. Cover time bands, cache, tiers, discounts, bundles, special meters, missing rates and discrepancies.
  - 2026-12-15 · v1 · **Approved**. Mapped source-specific rates, tiers, calendars, bundles and contract exceptions, including endpoint overrides. Next 12.
- [ ] **12 Commercial rules** — Define tariffs, authority, credit, reservations, charges, liabilities, payments and profit. Make each amount independently reproducible.
  - 2026-12-15 · v1 · **Approved**. Specified authorization, retail schedules, holds, payment evidence, reversals, external obligations and migration. Next 13.
- [ ] **13 Automation and agents** — Justify every interruption. Ask only for otherwise unobtainable information, intent or authority.
  - 2026-12-15 · v1 · **Approved**. Evaluated Flash cost, privacy, fallback and authority. Deterministic services retain execution. Next 14.
- [ ] **14 Failure and risk** — Specify prevention, isolation, recovery and reconciliation for price changes, outages, duplicates, concurrent changes and uncertain results.
  - 2026-12-15 · v1 · **Approved**. Reviewed ambiguous execution, retries, race conditions, partial failures and compatible recovery. Next 15.
- [ ] **15 Observability** — Establish what happened, who was affected, what Niu did, what recovered and who must act. Give each conclusion evidence and a time scope.

## 4. Challenge the business design

  - 2026-12-15 · v1 · **Approved**. Defined evidence, audience, timing, correction and counting rules across the full chain. Next 16.
- [ ] **16 Scenario walkthroughs** — Follow ordinary and exceptional cases under real Provider rules and business conditions. Reconcile service, authority and money.
  - 2026-12-15 · v1 · **Approved**. Recomputed source-specific costs, bill timing, credit exposure and audit records without claiming live provider acceptance. Next 17.
- [ ] **17 Counterexamples** — Seek cases that invalidate the design. Correct root causes, revisit affected decisions and record the outcome.
  - 2026-12-15 · v1 · **Approved**. Challenged identity, timing, authority and monetary rules with 17 counterexamples and refined evidence requirements. Next 18.
- [ ] **18 Coverage** — Map every user requirement and all issues under niu-b5il to stories, rules and acceptance criteria. Resolve gaps, contradictions and transferred responsibilities.

**Interaction design starts only after approval of steps 01 through 18.**

## 5. Design the experience

  - 2026-12-15 · v1 · **Approved**. Matched all 189 direct children including niu-00qv to stories, rules and acceptance checks. Reviewed related independent issues. No issue closed. Next 19.
- [ ] **19 Information architecture** — Organize capabilities around user tasks and justify every entry point.
  - 2026-12-15 · v1 · **Approved**. Mapped current and legacy routes to a task-based hierarchy, retaining object and filter context. Next 20.
- [ ] **20 Task flows** — Remove unnecessary steps, repeated inputs, decisions and confirmations from complete journeys.
  - 2026-12-15 · v1 · **Approved**. Traced task navigation, mutation boundaries, recovery and focus restoration for all 19 stories. Next 21.
- [ ] **21 Information and language** — Put outcomes first and verify every statement against actual behavior.
  - 2026-12-15 · v1 · **Approved**. Reviewed field purpose, action wording, choice scope, confirmation and proof requirements for each mutation. Next 22.
- [ ] **22 Wireframes** — Cover every page, subpage, dialog, empty state, pending operation, success, failure, permission loss and recovery.
  - 2026-12-15 · v1 · **Approved**. Reviewed 35 page and section wireframes, 46 mutation flows and state transitions across breakpoints. Next 23.
- [ ] **23 Interactive prototype** — Personally walk every story in one coherent design. Check continuity, return paths, reloads and interruptions.
  - 2026-12-15 · v1 · **Approved**. Reviewed interactive journeys, reloads, conflicts, and persisted prototype state. Live settlement remains unverified. Next 24.
- [ ] **24 Visual design** — Review the complete design and visual standards on desktop in light and dark, at 390 × 844 and at intermediate widths.

## 6. Final design review

2026-12-15 · R1 approved across all nine design criteria. Implementation acceptance remains separate.

**Record a separate decision before step 25.** Assess necessity, intuitive use, cognitive effort, automation, business correctness, ownership of risk, observability, consistency and value over direct Provider access. Any unsatisfactory finding returns the work to the earliest affected step. No implementation handoff is authorized before this review passes.

## 7. Freeze, implement and verify

  - 2026-12-15 · v1 · **Approved**. Reviewed light and dark desktop, intermediate and phone designs. Revised wrapped navigation, empty-state actions and keyboard return. Next 25.
- [ ] **25 Freeze** — The design owner verifies final approval and freezes one complete revision with its rationale and acceptance scope.
  - 2026-12-15 · v1 · **Approved**. Froze R1 including business behavior, interaction design, data and API requirements, migration and acceptance scope. Next 26.
- [ ] **26 Handoff** — The design owner sends the reviewed specification and acceptance criteria directly to niux. Verify acknowledgment of the exact version, scope and understanding.
  - 2026-12-15 · v1 · **Approved**. Verified direct acknowledgement, manifest digest, implementation scope, boundaries and isolated release baseline. Next 27.
- [ ] **27 Implementation** — niux implements the frozen design. The design owner checks the delivered revision, scope and runnable artifacts for completeness.
  - 2026-12-15 · v1 · **Approved**. Received the isolated implementation and corrective handoff. Verified artifacts, an incremental database upgrade and an authenticated local session. Next 28.
- [ ] **28 Independent implementation review** — The design owner compares actual behavior, state, visual quality and responsive layouts to the design. Return deviations to niux and recheck.
  - 2026-12-16 · v3 · Reopened after observing refused routes return to the callable catalog on timer expiry. Verify isolation, recovery with fresh evidence, alternate routes and settlement. Individual provider availability is not a delivery target.
  - 2026-12-16 · v2 · **Approved**. Rechecked shared pricing, channel disable and recovery, printed statements, direct links and ledger continuity. Hosted acceptance remains open. Next 29.
  - 2026-12-16 · **Approval withdrawn**. A second channel serving a priced public model incorrectly prompted the operator to add pricing and enable it again. Recheck all affected views before merging.
  - 2026-12-16 · v1 · **Approved**. Reviewed the corrected build, responsive views, upgrades, native protocols, local failover and accounting. Hosted client acceptance and external billing evidence remain outstanding. Next 29.
- [ ] **29 Live acceptance** — Independently verify Google AI Studio from first connection through real use, billing, upstream evidence, customer balances and recovery. Exercise Decken, Supen, unmodified Claude Code and unmodified Codex CLI on staging.
  - 2026-12-16 · **Blocked**. Candidate 1436771c deployed to staging. Four client outputs were verified. Hosted model access and independent upstream billing evidence remain open under niu-8ioi.
- [ ] **30 Production verification** — Follow the [release rules](../development/branching.md) for niu.io. Verify the deployed revision, journeys and final accounting evidence. Remove temporary qualification resources while preserving history.

## Review record for every step

Each step's document covers the question, factual basis, decision and reasoning, alternatives and tradeoffs, counterexamples and limits, self-review findings and revisions, and verdict with evidence. Verdicts are unreviewed, rejected or approved. There is no conditional approval. The design owner is responsible for quality at every step, including work implemented by niux.

For integrated behavior, inspect actual current inputs end to end and independently verify the resulting artifacts. Fixtures, screenshots, documents, assignments and release events cannot establish acceptance.
