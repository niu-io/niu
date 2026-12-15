# Niu administration design plan

**1 of 30 complete · Current 02 · Final design review pending · Implementation on hold**

Read this plan before resuming. Work only on the first unchecked step. Existing drafts, code and historical reviews are research inputs. They confer no approval.

- `[ ]` means incomplete, unreviewed or rejected.
- `[x]` means the deliverable is complete and the design owner has personally reviewed and approved its quality against the stated criteria. A draft, assignment or release alone never qualifies.
- Update this file immediately after each step, before starting the next one. Under that item record the date, artifact link and revision, review findings, decision, evidence and next step. Update the summary above and the owner's Chinese checklist together. Keep issue ownership and defect status in Beads.
- A failed review stops progression. Record the defect and revision. If new evidence overturns an earlier decision, reopen that item and all dependent approvals. Keep the prior review history. Resume at the earliest affected step.

## 1. Understand the product

- [x] **01 Product definition** — Identify the audience, problem, value over direct access and observable outcome.
  - 2026-12-15 · [Product definition](product-focus.md#administration-product-definition) · e0971244 · **Approved**. Reviewed ownership, direct access, single-source delegation, changes in supply and disputed bills. Included failed and abandoned tasks in the comparison. Measured benefits remain unproven. Next 02.
- [ ] **02 Current experience** — Operate every real administration route, subpage, dialog and critical state. Document actual behavior, failure causes and impact.
  - 2026-12-15 · Current experience audit v1 · **Not approved**. Compared observed navigation with the [release route inventory](../../apps/dashboard/app/routes.ts). Empty lists did not establish the behavior of approval and incident workflows. Continue step 02 with populated states and conditional dialogs. Evidence stays private.
  - 2026-12-15 · Current experience audit v2 · **Not approved**. Reviewed populated approval, role change and incident paths on a separate installation of release revision `316af989`. Compared the submitted requests with customer charges and provider obligations. Legacy currency migration, changes to existing media contracts and credit refund states still lack direct observation. Continue step 02. No implementation handoff.
  - 2026-12-15 · Current experience audit v3 · **Not approved**. Reconciled a live request on the isolated installation against a published credit tariff, the customer debit, subsequent restoration and the retained provider obligation. Original-payment refunds, legacy installations with absent or mismatched currency and existing media contract changes remain unobserved. Continue step 02.
- [ ] **03 Industry research** — Examine first-party, aggregator and cloud operating models. Retain sources, dates, applicability, tradeoffs and counterexamples.
- [ ] **04 User research** — Establish goals, authority, knowledge, frequency and difficulties by role. Distinguish facts from hypotheses.

## 2. Define the requirements

- [ ] **05 Scenarios** — Cover first use, daily operations, business changes, failures, recovery and exit. Define triggers and end states.
- [ ] **06 User stories** — State who needs what, in which circumstances, why, and what observable result satisfies each story.
- [ ] **07 Journeys** — Trace each need to a verified outcome. Account for every action and wait by people, agents and Niu. Expose hidden manual work.
- [ ] **08 Requirements** — Write the product requirements and justify what is essential, automatic, unnecessary for people or out of scope.

## 3. Design the business behavior

- [ ] **09 Concepts** — Explain models, publishers, channels, Provider accounts, credentials, customers and workspaces independently of storage structure.
- [ ] **10 Supply** — Specify key-only connection, automatic discovery and verification, equivalent sources, duplicate prevention and safe rotation without requiring callers to choose a channel.
- [ ] **11 Procurement** — Check each native schedule against original sources. Cover time bands, cache, tiers, discounts, bundles, special meters, missing rates and discrepancies.
- [ ] **12 Commercial rules** — Define tariffs, authority, credit, reservations, charges, liabilities, payments and profit. Make each amount independently reproducible.
- [ ] **13 Automation and agents** — Justify every interruption. Ask only for otherwise unobtainable information, intent or authority.
- [ ] **14 Failure and risk** — Specify prevention, isolation, recovery and reconciliation for price changes, outages, duplicates, concurrent changes and uncertain results.
- [ ] **15 Observability** — Establish what happened, who was affected, what Niu did, what recovered and who must act. Give each conclusion evidence and a time scope.

## 4. Challenge the business design

- [ ] **16 Scenario walkthroughs** — Follow ordinary and exceptional cases under real Provider rules and business conditions. Reconcile service, authority and money.
- [ ] **17 Counterexamples** — Seek cases that invalidate the design. Correct root causes, revisit affected decisions and record the outcome.
- [ ] **18 Coverage** — Map every user requirement and all issues under niu-b5il to stories, rules and acceptance criteria. Resolve gaps, contradictions and transferred responsibilities.

**Interaction design starts only after approval of steps 01 through 18.**

## 5. Design the experience

- [ ] **19 Information architecture** — Organize capabilities around user tasks and justify every entry point.
- [ ] **20 Task flows** — Remove unnecessary steps, repeated inputs, decisions and confirmations from complete journeys.
- [ ] **21 Information and language** — Put outcomes first and verify every statement against actual behavior.
- [ ] **22 Wireframes** — Cover every page, subpage, dialog, empty state, pending operation, success, failure, permission loss and recovery.
- [ ] **23 Interactive prototype** — Personally walk every story in one coherent design. Check continuity, return paths, reloads and interruptions.
- [ ] **24 Visual design** — Review the complete design and visual standards on desktop in light and dark, at 390 × 844 and at intermediate widths.

## 6. Final design review

**Record a separate decision before step 25.** Assess necessity, intuitive use, cognitive effort, automation, business correctness, ownership of risk, observability, consistency and value over direct Provider access. Any unsatisfactory finding returns the work to the earliest affected step. No implementation handoff is authorized before this review passes.

## 7. Freeze, implement and verify

- [ ] **25 Freeze** — The design owner verifies final approval and freezes one complete revision with its rationale and acceptance scope.
- [ ] **26 Handoff** — The design owner sends the reviewed specification and acceptance criteria directly to niux. Verify acknowledgment of the exact version, scope and understanding.
- [ ] **27 Implementation** — niux implements the frozen design. The design owner checks the delivered revision, scope and runnable artifacts for completeness.
- [ ] **28 Independent implementation review** — The design owner compares actual behavior, state, visual quality and responsive layouts to the design. Return deviations to niux and recheck.
- [ ] **29 Live acceptance** — Independently verify Google AI Studio from first connection through real use, billing, upstream evidence, customer balances and recovery. Exercise Decken, Supen, unmodified Claude Code and unmodified Codex CLI on staging.
- [ ] **30 Production verification** — Follow the [release rules](../development/branching.md) for niu.io. Verify the deployed revision, journeys and final accounting evidence. Remove temporary qualification resources while preserving history.

## Review record for every step

Each step's document covers the question, factual basis, decision and reasoning, alternatives and tradeoffs, counterexamples and limits, self-review findings and revisions, and verdict with evidence. Verdicts are unreviewed, rejected or approved. There is no conditional approval. The design owner is responsible for quality at every step, including work implemented by niux.

For integrated behavior, inspect actual current inputs end to end and independently verify the resulting artifacts. Fixtures, screenshots, documents, assignments and release events cannot establish acceptance.
