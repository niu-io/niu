# Niu public repository


Directory search includes the status text displayed in the active language. Responsive tables that turn records into stacked lists keep separators between records and remove inherited cell borders within each record.

A model-specific trial URL keeps its composer and matching unsent draft through a reload. Only an explicit saved-session destination can override that model intent with a conversation.

Standalone catalog detail pages provide a level-one heading identifying the model or its unavailable state. Embedded details retain the heading hierarchy of their parent shell.

Label downloadable API contracts by their audience when the adjacent reference covers a broader set of operations.

Programmatic dialogs restore keyboard focus to the control that opened them. If saving removes the opener, restore focus to an available control in the same directory.

Collapsed off-canvas sidebars exclude their controls from keyboard navigation. Opening a desktop drawer from its controlling button moves focus into it. Dismissing the drawer returns focus to the opener. Compact icon rails remain operable.

Authentication detours preserve the approved sign-in destination. Field validation focuses and identifies the invalid input, and editing that field clears its validation notice. Authentication header resources and preference menus stay reachable at 320 CSS pixels in both languages.


Write product documentation in English. Keep the Niu brand assets and theme tokens. The product name is Niu in English UI and documentation, never niu.io or NIU.IO. Keep niu.io only as the domain in URLs and technical configuration. Use 牛元 as the Chinese brand name in Chinese-language content (Niu 牛元 when paired with the English brand); 牛刀 is the retired name.

Keep marketing source in the separate `niu-io/website` repository. Niu owns the public catalog, dashboard, docs and APIs; the hosted distribution composes their pinned artifacts under the single `niu.io` domain. Do not introduce a separate application subdomain or make community builds depend on website or private source. Follow `docs/architecture/repository-ownership.md` for route and asset ownership.

This repository contains only Niu's public project. Internal research, enterprise source, private issue URLs, local source paths, customer records, and secrets must not enter the public tree. Retain upstream copyright and license attribution for selectively reused code.

The implementation reuses individual source modules, not a complete upstream repository or its history. Keep each imported module small, traceable, independently licensed, and explicit about behavior that remains unimplemented.

## Agent-oriented product direction

Follow [product principles](docs/product/agent-oriented-principles.md) and the [documentation contract](docs/development/agent-documentation.md) when changing product, integrations, docs or marketing. Niu is **The Model Platform for Agents**: it supplies trustworthy information and authorized model-management capabilities. Coding agents own task completion and quality/cost decisions; Niu does not promise optimal value or task success. Invocation is only one part of model management.

Design direct agent discovery, operation, verification and recovery. Humans set goals and authority and review important changes; do not make them relay machine-readable information. Keep required human reading to orientation and agent-led onboarding. Other references primarily serve coding agents; model trials and request/performance/cost inspection remain useful human surfaces. Host-native coding-agent plugins complement MCP and share its underlying contracts; distinguish them from server-side Niu plugins and distinguish host hooks from platform events. Label planned capabilities and current authorization limits explicitly.

## Work tracking and review follow-up

Use **Beads (`bd`) as the primary work tracker**, especially for tasks discovered during code, API and UX reviews. Run `bd prime` at session start and after compaction; use `bd ready`, `bd show <id>` and `bd update <id> --claim` before starting tracked work. Use a distinct public-safe `BEADS_ACTOR` for each concurrent worker. Keep task ownership, priority, dependencies, progress, blockers and acceptance evidence in Beads. See [the workflow](docs/development/beads.md) for setup, synchronization and handoff.

Before creating a review task, search for the existing finding/reference and update or reopen it rather than duplicating it. Record the trigger, impact, source/revision, evidence limits and observable acceptance criteria; link related findings and use blocking edges only for real prerequisites. Revalidate older findings against the current implementation before changing code. A review-only request permits review records and task capture, not product implementation.

Markdown holds durable requirements, review evidence, design decisions and dated verification records; link those records to the bead. Do not maintain a second live backlog, owner/status table or TODO checklist in Markdown. Historical review statuses remain dated evidence, with current execution state in Beads. Use GitHub Issues only when explicitly requested or needed for external/public discussion; link them to the bead instead of mirroring the backlog or automatically publishing review findings.

Keep a task open while implementation awaits verification; use a `needs-verification` label when useful. Close it only with evidence matching its acceptance scope, or an explicit duplicate/rejected/superseded disposition. In the handoff record completed work, unverified behavior, blockers and the next action. Commit the Dolt working set, refresh the portable issue snapshot, and commit and push verified changes unless the user asks to keep them local; report any unpushed state honestly. Keep changes scoped to the active task.

## Branch model and production promotion

Branch every product change from the current `release/<minor>` branch (currently `release/0.3`), merge verified work back into `release/<minor>`, and push `release/<minor>` to `origin`. `main` is production and receives only a staging-accepted `release/<minor>`; never commit product changes to `main` directly, and never force-push `main` or a release branch. Create release tags on the release branch after staging acceptance. See [the branch model](docs/development/branching.md) for the flow, staging gate and cleanup rules.

## API route naming

Use a single word for each API route segment unless a compound is strictly necessary to preserve meaning or an external compatibility contract. Prefer concise resource nouns and resource hierarchy over concatenated internal type names. Apply route changes consistently to handlers, contracts, SDKs, consumers, tests and generated documentation.

## Remote development

Use SSH for authorized remote inspection and configuration transfers. Do not use Supen to inspect remote sessions or coordinate development unless the user explicitly requests it. Keep transferred credentials outside the public repository.

Registration review rows keep the applicant identity and available decision actions readable without horizontal scrolling across desktop, tablet and phone widths.

## Dashboard choice controls

Legacy links to tabbed platform settings must open the matching canonical tab with its sibling navigation visible, preserving other query parameters and the fragment. New entry points link directly to the canonical tab.

Never use a native HTML `<select>` / `<option>` control, the shadcn Select component, or a hand-built Select/Dropdown abstraction anywhere in the product UI. This is a hard design rule, not a preference. Compose the installed shadcn `DropdownMenu`, `DropdownMenuTrigger`, `DropdownMenuContent`, and the appropriate menu item primitives directly at each call site for choice menus, including single-choice form fields, workspace/model selectors, and filters. Use the shared menu primitives' icon gutter and spacing; do not override their internal layout with local CSS. Single-choice and multiple-choice items show the selected state as a check on the right, with text and optional icons aligned to ordinary action items. Keep Radix radio/checkbox semantics; do not add a left radio dot or an extra selection column. See `docs/ux/menu-review-2026-11-01.md` for the agreed convention and audit evidence. Verify each changed menu in the browser, including open state and alignment, before reporting completion.

Customer access lists expose one setup action in the tab content. Keep balance policy with billing and describe an empty member list in terms of members.

Customer access lists retain workspace links, member roles and workspace scope on narrow screens. Show labeled values within each row without horizontal scrolling.

Customer and API key directories keep their primary creation action visibly labeled at every width. The key directory shows one creation action even when an active filter hides historical keys.

## Shared UI components

Use the shadcn CLI as the source for standard UI primitives. Use its installed `Button`, `Input`, `Textarea`, `Checkbox`, `Label`, `Dialog`, `DropdownMenu`, `Popover`, `Sidebar`, `Tabs`, `Card`, `Badge`, `Alert`, `Table`, and `Tooltip` components directly at their call sites. Do not hand-build or add wrapper components that duplicate those controls, overlays, navigation, tables, or form primitives; do not create a parallel component library. Do not substitute raw native buttons, text fields, checkboxes, textareas, or data tables where the corresponding shadcn component exists. Keep custom components for Niu-specific behavior, page compositions with no shadcn equivalent, and branded assets. When a needed primitive is missing, install it with the shadcn CLI before considering a custom implementation.

## Dialogs and page simplicity

Customer access handoff presents a copyable sign-in address for the current installation. Keep first-request instructions in the linked guide.

Registration policy and the registration review queue link directly to each other within their owning Settings and Customers tabs. Display the pending count on the review action when positive.

Follow [the UI consistency standard](docs/ux/ui-consistency-standard.md) for all dashboard pages, dialogs, choice controls, composers, loading states, and visual tokens. Keep management and detail pages as scannable reading and inspection surfaces (tables or concise single-panel key-value summaries) without multi-card sprawl or walls of explanatory prose. Every page-level create, edit, rename, publish, limit-setting, and destructive confirmation action must open an installed shadcn `Dialog` (`DialogHeader`, bounded scrollable body such as `max-h-[90dvh] overflow-y-auto`, and `DialogFooter` with cancellation and primary submit actions, restoring focus to its trigger via `onCloseAutoFocus`). Never replace a read view in place with an inline edit form, embed permanent mutation forms inside a summary page, or expand inline confirmation strips on pages. Conversely, never open a nested `Dialog` inside an already-open modal (such as the global `Settings` dialog); keep secondary flows inside an active modal inline or in-dialog views. Never collapse an open dialog's form or detail frame into a full-body skeleton or raw loading paragraph while fetching choice options or secondary metadata; keep the frame stably mounted and show loading inside the affected control or data region.

A filtered registration queue with zero results shows the relevant empty title. Omit raw submission URLs and generic audit explanations.

Localize billing request counts as complete phrases so each language controls the order of the count, noun and settlement status.

A tab that groups multiple entity types must not show an unlabeled count for just one type. Keep counts with the entity they describe.

## Icons

Use only Lucide React and Tabler Icons for product controls and navigation. Choose icons for their meaning; both libraries are allowed. Keep navigation size, stroke weight and alignment consistent, and use the same icon for the same feature across the sidebar and account menu.

Consider Tabler alongside Lucide when choosing icons. Generations uses Tabler `sparkles`; Chat sessions use Tabler `message-chatbot`; `sparkle-highlight` is another suitable candidate for generative AI actions. Do not limit icon selection to Lucide or add Phosphor or IconPark.

In narrow headers, truncate the parent breadcrumb before clipping a short current page title. Keep the workspace picker and page actions reachable.

After a registration queue refresh or review decision, the queue, customer tab and navigation badges reflect the same pending count, including zero.

## Workspace terminology

Use **workspace** consistently for Niu's customer-facing scope. Do not call the same Niu entity a **project** in product UI, guidance, or generated setup commands. Keep legacy `project` / `project_id` names only where required by existing API, database, or compatibility contracts; translate them to workspace terminology at the product boundary.

## User-reported issues are global requirements

Audit history distinguishes an empty filtered result from an empty journal. Clearing filters resets the category and query together and returns focus to search.

Treat every defect or UX/engineering complaint raised by the user as a **global product requirement**, never as a one-off local patch. For every user-reported issue:

1. Identify the shared root cause in the underlying UI primitive, base stylesheet, backend contract, or operational workflow.
2. Fix the default behavior so the same class of defect is prevented structurally across the entire product, and sweep the whole repository to clean up every sibling occurrence.
3. Codify the resulting invariant in `AGENTS.md` and [the UI consistency standard](docs/ux/ui-consistency-standard.md), and add an automated regression test (e.g. [PrimitivesConsistency.test.tsx](apps/dashboard/test/ui/PrimitivesConsistency.test.tsx) or Rust integration tests) so future changes cannot reintroduce it.

Standing global invariants established from user feedback:

- **Card-free, vertically centered, spacious empty placeholders**: `<Empty>` must stay transparent and card-free (`bg-transparent`, no `bg-card` / `bg-muted` card slabs, no `rounded-[var(--radius-panel)]`, no decorative shadows) across sidebars, drawers, dialogs, embedded sections, and full-width management pages. Full-page empty states (including Guardrails, Events, Routing, Evaluations, and Registrations) MUST optically center in the remaining viewport height via the shared flex canvas rules in `apps/dashboard/app/styles/surfaces.css` (never trapped in the upper half by hardcoded `min-h-[...]` caps or `flex: 0 0 auto` overrides) and breathe comfortably using `<Empty>`'s spacious defaults (`gap-5`, 16px `leading-snug` title, 14px `max-w-[36rem]` `text-balance` relaxed description, and `max-w-xl` action row so 2–3 buttons align on one horizontal row with clear primary/secondary hierarchy instead of cramping inside `max-w-sm`). Narrow rails (such as Generations `Sessions`) override with compact padding and an unboxed muted icon (`EmptyMedia` default variant). Empty-state descriptions may identify a prerequisite. Omit instructions that simply restate the adjacent action labels. Standalone public catalog pages inherit the same available-height canvas for missing models and empty search results.
- **Default-safe form and dialog field spacing**: `<Label>` must use CJK-safe line height (`leading-snug`, never `leading-none`). Every labeled field in forms, dialogs, and popovers pairs `<Label>` and its control inside an explicit `grid gap-2` (or `space-y-2`) container with uniform label weight and control height, backed by the zero-specificity CSS field-spacing safeguard in `apps/dashboard/app/styles/foundation.css` so text and controls can never overlap by default. Registration validation focuses the first invalid field and associates the inline error with that control. Editing an unrelated field preserves the error.
- **Staging post-test data hygiene**: Whenever tests or verification run against staging, clean up all created test customers/organizations, test workspaces, test operators/API keys, and test request/billing debris upon completion while preserving baseline staging configuration (default workspace, staging admin/demo logins, Providers, Vendors, Offers, and Standard Prices). Disable temporary upstream qualification connections after verification and confirm their aliases have disappeared from the customer catalog. Preserve prior request and settlement records.
- **Prerequisite-aware entry points and in-place resolution**: Never route a user into a workspace surface whose required prerequisite is known to be absent (for example, directing a workspace with `active_key_count === 0` from Overview or Models into Playground/Generations without surfacing the missing API key first), and never open an empty selector dropdown as an error response when a required resource is missing. Always guide the user honestly according to their permissions and, when they have write permission, provide a 1-click in-place resolution (such as auto-creating a revocable default `"Playground"` API key with explicit user confirmation) alongside custom setup so they never bounce through dead-end detours. Present default and custom key setup together in the confirmation dialog. A composer that opens this dialog needs only one setup action. Show video prompt examples only when the composer can accept them. Keep prerequisite actions next to the new-video heading. Empty workspace Logs and Usage link writers directly to key creation when no key is active. Readers see the missing prerequisite without a mutation action. Filtered empty results offer filter recovery. On workspace Overview, expose a prerequisite action once. Keep the primary action visibly labeled on phones and use status counts to inspect the underlying resources. Direct video-mode links open the Video composer and its existing availability or setup state. A saved session retains its own workflow.
- **Viewport-appropriate information density over rigid single-column sprawl**: Full-width canvas utilization means never trapping pages inside an artificial centered column — it does NOT mean stretching individual browsable items awkwardly across 1400px–2560px of horizontal space, nor cramping cards below readable widths. Browsable item directories (such as the public and workspace Models catalog and `CardGridSkeleton`) MUST render as a responsive multi-column card grid (`repeat(auto-fill, minmax(min(100%, 352px), 1fr))`) so desktop viewports display 3–5 comfortable, equal-height cards per row without truncating model titles, wrapping 4 capability badges, or clipping model IDs, collapsing cleanly to 2 columns on tablet and 1 column on mobile. Every UX review must evaluate real spatial ergonomics, scan density, and viewport fit rather than checking rules mechanically.
- **Unified docs shell and zero unscoped third-party CSS**: Never embed third-party full-viewport SPA widgets with unscoped global stylesheets (such as `@scalar/api-reference-react`) inside the Starlight documentation shell, and never hide `.sidebar-pane` or shift the top header on a documentation subroute. Interactive API debugging belongs natively inside the shared Niu docs shell using installed shadcn primitives (`OperationTryIt` on `/docs/api/rest/<slug>/` pages and `ApiExplorer` on `/docs/api/explorer/`) so styles, navigation, light/dark themes, and `<ClientRouter />` transitions stay 100% cohesive with zero cross-page CSS bleed.
- **Top-bar section tabs replace redundant static page titles**: On top-level single-crumb management pages whose primary view is partitioned by top-level section `<Tabs>` (such as Customers `Customers | Registrations`, Platform Settings, Connection Incidents, standalone Payments, multi-mode Standard Pricing) AND on multi-tabbed workspace/activity sections rendered via `ShellSectionTabs` (`General | Guardrails | Events`, `Models | Routing | Evaluations`, `Usage | Spending | Statements | Rates`, `Overview | Logs`), render those tabs directly in the top header bar (`#dashboard-page-tabs`), aligned flush with `.page-content`'s horizontal gutter and anchored by a subtle header bottom hairline divider, instead of stacking a redundant static title/breadcrumb above a second tab strip. Never stack two rows of horizontal tabs on top of each other: exclude entity detail subroutes (`/events/:slug`, `/routing/:slug`, `/evaluations/:slug`, `/models/:id`) from `ShellSectionTabs` (preserving interactive parent breadcrumbs), flatten peer billing subviews into the single top-bar strip, and place secondary audit/history inspection views (such as Guardrails `Blocked requests` and `History`) in the top-right header action slot opening single-level dialogs (with in-dialog subviews, never nested `<Dialog>`s). Keep the route `<h1>` accessible (`sr-only` when header tabs are active), and scope legitimate nested sub-tabs inside tab content with `<PageHeaderTabsTargetContext.Provider value="">`.
- **Compact dialog controls and explicit zero-price / below-cost safeguards**: Direct-child utility buttons inside `DialogContent` (which uses CSS `grid`) must never stretch full dialog width (`foundation.css` enforces `:where([data-slot="dialog-content"]) > :where([data-slot="button"]:not([data-slot="dialog-close"])) { justify-self: start; width: auto; }`); place dialog refresh actions as compact header icon buttons and pagination/close actions in `<DialogFooter>`. Always label admin publication notes (`Publication note:` / `发布备注：`) instead of rendering unlabeled floating strings above pricing tables, surface `below_cost` / `$0.00` (free) alerts directly inside price history dialogs, and require explicit confirmation before publishing a `$0.00` customer text rate.
- **Explicit Provider supply readiness on Standard Pricing**: Saved commercial standard prices persist independently of Provider enablement, so Standard Pricing MUST surface live commercial supply readiness (`active` with active Provider names, `inactive` when routes/credentials/offers are disabled, or `unconfigured` when no route exists), sort active-supply models first, provide a shadcn `DropdownMenu` supply-status filter, and never mask unsupplied historical prices behind a vague `"Comparison unavailable"` label.
- **Unified two-tab Provider detail (`Configuration | Analytics`), default-all model access, and zero Provider member UI**: Upstream Providers are platform-managed vendor connections — Providers inspect usage on their own vendor consoles, never by logging into a customer's Niu installation. Provider detail (`/admin/providers/:provider`) exposes strictly two tabs: **Configuration** (`配置`, consolidating profile + default integration, API keys, and model access/discount policy onto one scannable page) and **Analytics** (`统计`, consolidating 90-day model/media usage, payables, and settlements). Never expose a Provider `Members` tab, member-assignment dialog, or member-referencing deletion copy, and never dump the entire 300-row model catalog onto the Configuration page by default: default to **All models** with **no discount (`100%`)**, list models inline only when **Allowlist** or **Blocklist** is active, and place full catalog inspection inside the bounded **Browse models** dialog (with in-dialog subviews, never nested `<Dialog>`s). Inside a Provider's Configuration page, scope API key creation strictly to that Provider: hide the redundant `Provider` selector, inherit the Provider's existing connection or backend preset protocol/`api_base` (never defaulting non-OpenRouter Providers to `'openrouter'` or `'https://openrouter.ai/api/v1'`, and hiding `OpenRouter API` on non-OpenRouter Providers), omit per-key `Connection integration` overrides, render neutral key icons (`IconKey`) on key rows rather than guessing rival brand logos from `api_base`, lock built-in brand Provider integrations (`openrouter`, `qiniu`, `deepseek`, `babelark`, `fastrouter`) as read-only presets, and restrict custom Provider integration choices to gateway types (`custom`, `newapi`, `litellm`) without imposing backend domain blocklists on private/regional/proxy endpoints.
- **Distinguish unconfigured (`Pending setup` / `待配置`) from disabled (`Disabled` / `已停用`) across all resource states**: Never label an unconfigured resource (such as a Provider with zero stored API key credentials `configured_api_keys === 0` or an erased connection `!has_credential`, zero imported models, or unconfigured model pricing) as `"disabled"` or `"not enabled"` (`未启用` / `已停用`). Surface missing setup explicitly as **Pending setup** (`待配置`) with the concrete missing prerequisite (**API key not configured** / `API 密钥未配置`, **No models imported yet** / `尚未导入模型`, **Model pricing not configured** / `模型价格未配置`), reserving **disabled** (`已停用`) strictly for resources that already hold saved configuration and were explicitly turned off.
- **Unmistakable `aria-pressed="true"` active state on choice/preset/toggle buttons**: Never distinguish selected vs. unselected choice/preset buttons solely by swapping `variant="secondary"` against `variant="outline"` (whose backgrounds collapse in dark mode and leave the selected option borderless and dimmer than unselected items). Always express choice/toggle selection with `aria-pressed={selected}` on shared `<Button>` controls, backed by the `--choice-active-bg` / `--choice-active-fg` / `--choice-active-border` brand-tinted selection tokens in `apps/dashboard/app/styles/foundation.css` and `apps/dashboard/app/components/ui/button.tsx` so active selections stand out unmistakably in both light and dark themes.
- **Reserve `Not published` (`未发布`) strictly for unpublished commercial availability, use concise `Try` (`试用`) on model cards, enforce Provider-slug prefixes on model import, and restrict `own_api_key` connections to Internal mode**: Standard OpenAI-compatible `/v1/models` endpoints omit OpenRouter-style `output_modalities`; non-video Chat Completions routes must project `generation_capabilities.chat = true` (unless the identifier denotes a non-chat modality) rather than splintering model cards into conflicting `"Open Generations"` (`打开多模态生成`), `"Try in Chat"` (`在对话中试用`), and `"Capabilities not published"` (`能力未发布`) branches. Single-workflow callable model cards and detail pages use concise **`Try`** (`试用`, disambiguating `Try chat` / `Try video` only when one model offers both simultaneously), preserve distinguishing date suffixes when dated and undated sibling variants coexist, and reserve **`Not published`** (`未发布`) strictly for uncallable commercial models (`callable === false`). Model imports (`POST /api/v1/admin/providers/connections/{id}/import`) always derive `<provider>/<model>` prefixes from the owning Provider's `slug` (never the API-key label `vendor.name`), and commercial `Resale` mode rejects creating or assigning `personal_organization_id` (`own_api_key`) connections.
- **Centralized shell, overlay, and gutter defaults**: Page gutters, header-tab placement, dialog framing/scroll bounds, title leading and close-control space MUST come from the shared shell/primitives (`--page-gutter`, `PageHeader`, `ShellSectionTabs`, `DialogContent`, `DialogHeader`) rather than per-page utility stacks. `--page-gutter` (32/24/16px) is the single source shared by `.page-content` and `.dashboard-page-header`, so header tabs always align flush with page content; below the desktop rail breakpoint (<=959px) tab strips move to their own full-width 40px row instead of sharing the 56px control row with the navigation toggle. Never read `document` during render to decide whether to render a local tab strip, dialog frame, or header layout (resolve portal hosts in `useLayoutEffect` and keep an inline SSR fallback); never duplicate a shell tab destination locally. Feature styles may describe unique compositions, not re-implement shared surface, typography, or overlay defaults.
- **Zero cell text bleed on fixed-layout tables and Tailwind-safe table layering**: Baseline bare `table`/`th`/`td` rules MUST live inside `@layer base` in `apps/dashboard/app/styles/foundation.css` (never unlayered in `shell.css` or `foundation.css`) so Tailwind utility padding and font-size overrides on shadcn `<TableHead>` / `<TableCell>` always apply cleanly without `!important`. Every table using `table-layout: fixed` (`table.table-fixed`, `.billing-transactions`, `.billing-invoices`, `.gateway-request-table`, `.activity-charge-breakdown table`, `.operator-session-table table`) must size its fixed timestamp/date/status columns to fit full localized date+time strings (e.g. `2026年11月23日 19:38` / `Nov 23, 2026, 7:38 PM`) AND enforce `overflow: hidden; text-overflow: ellipsis;` via the global safeguard in `apps/dashboard/app/styles/foundation.css` so nowrap cell content can never paint over an adjacent column.
- **No gapless flex-column detail surfaces, CJK-unsafe `leading-none` titles, or negative top margins**: Under Tailwind v4 Preflight (`p, h1..h6, dl { margin: 0 }`), every vertical content container (`flex-direction: column`) such as `.model-route-detail` MUST declare an explicit `gap` (never rely on ad-hoc margins on only half its children) so prose paragraphs can never touch adjacent button bars or controls; `foundation.css` backs this with a zero-specificity prose-before-button fallback for unstyled block containers. Shared title primitives (`CardTitle`, `DialogTitle`, `Label`) MUST use CJK-safe line height (`leading-snug`, never `leading-none`), and global stylesheets must never apply negative top margins (`margin-top < 0`) to banners or section intros (`.provider-intro`, `.operator-error`).
- **Concise Chinese product labels**: Navigation, buttons, field labels, statuses, and actions use the shortest unambiguous Chinese noun or verb; drop scope or qualifier wording already established by the surrounding surface, icon, or entity name (for example Settings navigation `外观 / 成员 / 额度 / 关于`, actions `保存 / 更换 / 修改 / 更新 / 详情 / 反馈`, and the model trial action `试用`). Never keep literal or verbose translations such as `在对话中试用` or `打开多模态生成` when the action is simply `试用`. Keep English labels coherent, preserve entity and commercial terms, and never shorten an explanatory, status, or metric label in a way that changes meaning — use complete forms such as `可用余额` / `账面余额` / `请求预留` / `已关闭` where the shorter word would be ambiguous.
- **Stable grouped Settings frame**: The global Settings dialog keeps one stable frame across every section (currently `min(760px, calc(100dvh - 2rem))`). Never size the modal from the active section's content height; that makes the frame jump when switching tabs. Group sparse sections with dividers and section headings inside the fixed frame, and let long sections scroll within the content region. Do not render a visible global title bar or lead strip inside the modal; keep the dialog title screen-reader-only, reserve top space for the floating close control, and render only section-specific actions in a compact right-aligned row when they exist. On phones the section picker keeps clear space from the close control. About is one centered identity/resource composition (max ~560px), not a stretched two-column frame with a bottom-pinned legal footer.
- **No trailing arrow icons in button labels**: Do not append `ArrowUpRight`, `ArrowRight`, or `IconExternalLink` after an action label. Use a leading meaningful icon, no icon, or a trailing `ChevronRight` (`>`) only for directional navigation; external destinations use a leading external-link icon or an accessible “opens in a new tab” label. The model-card trial action carries no trailing arrow.
- **Readable keys and actionable trial CTAs**: Management lists must never truncate the field the user needs for a decision into an unreadable fixed table column. The API key directory shows model access, limits, expiry, and last use in a responsive row/list, keeps aliases readable without horizontal scrolling at desktop, tablet, and phone widths, and uses a popable model count only for multi-model keys. Model-card trial actions use a visible button/link affordance, never a bare text link indistinguishable from metadata; do not append a trailing arrow.
- **Referentially stable `<Navigate>` props, silent `sr-only` skeleton labels, and zero false-negative loading flashes**: Never pass an inline object literal (`state={{ ... }}` or `to={{ ... }}`) to React Router `<Navigate>`: `<Navigate>` compares `state` by identity in its effect dependencies and will restart an async `clientLoader` transition in a tight infinite loop that freezes the browser renderer. Always hoist constant redirect state to module scope or memoize it with `useMemo`. Shared skeleton primitives (`PageSkeletons.tsx`) keep their `label` accessible via `sr-only` `role="status"` spans rather than rendering visible raw `"Loading…"` / `"正在加载…"` strings above shimmer bars, and overview/checklist surfaces (`/admin`, `/workspaces/:workspace`) must gate zero-resource `"Action needed"` / `"Admin setup"` warnings until their snapshot or catalog load settles. Background session restoration (`/api/v1/session`) retries transient `502`/`503`/`504`/`408`/network blips before giving up so brief gateway blips never eject signed-in users to `/login`.

- **Transparent top navigation bars at rest, frosted glass on scroll**: Every sticky or fixed top navigation bar across public and signed-in surfaces (`.public-header` on `/`, `/blog/*`, and `/compare/*`, `header.header` on `/docs/*`, `.public-models-topbar` on `/models/*`, and `.dashboard-page-header` in the workspace/admin shell) MUST stay 100% transparent when unscrolled (`background: transparent`, `border-bottom-color: transparent`, `box-shadow: none`, and `backdrop-filter: none` — never applying `backdrop-filter` or a `94%` opaque fill at `scrollY === 0`) and transition smoothly to genuine frosted glass once scrolled (`scrollY > 8` / `scrollTop > 8`: `color-mix(in srgb, var(--background) 72%, transparent)` in light mode, `68%` in dark mode, `saturate(180%) blur(20px)`, and a subtle bottom hairline, with an opaque `@supports not` fallback scoped strictly to the scrolled selector).
- **Unified credit-governed workflow (no self-use vs. resale UI split)**: Never split dashboard navigation, settings, billing, or Provider setup into separate `"Internal use"` (`自用模式`) and `"Resale"` (`转售模式`) modes. Every Niu deployment runs one unified workflow (`Providers -> Standard Pricing -> Customers/Organizations -> Workspaces -> Ledger/Billing`), where self-use and internal postpaid teams are represented by **`unlimited_credit = true`** (`无限授信`, permitting continuous negative-balance arrears without online payment-gateway setup while preserving workspace and API key spending limits) and external customers default to prepaid (`unlimited_credit = false, credit_limit_nanos = 0`). Customer balance surfaces (`AccountBilling`, `OrgBalanceStrip`, `Customers`, `CustomerDetail`) must display `Unlimited credit` (`无限授信`) cleanly and never show `Insufficient funds` (`余额不足`) alerts on `unlimited_credit` accounts.
- Monetary and credit text pricing editors share the same context bands. The base band starts at zero. Additional bands start at strictly increasing positive whole-token counts, with at most 32 additional bands.
- **Default Standard Pricing aligned 1:1 with Provider rates and zero false `below_cost` alerts**: Default customer standard prices MUST match the Provider's standard price (`100%`, no discount) across every dimension (`prompt_rate`, `completion_rate`, `cached_prompt_rate`, `cache_write_prompt_rate`, `reasoning_completion_rate`, and `context_tiers`), repairing any stale below-cost standard price during Provider sync and prefilling Provider rates when manually publishing text prices. Equal unit rates (`100%` no discount, `sell == purchase`) and inactive/unsupplied routes (`active_supply_routes === 0`) MUST NEVER trigger `below_cost` (`低于采购成本`) warnings. For active supply with comparable rates, use the exact saved selling and purchase amounts in each band. A zero selling rate against a one-nanounit purchase rate has a negative unit spread.

A catalog model can be labeled free only when the complete applicable tariff establishes zero charges, including all token categories, context tiers, the request fee and the minimum charge. Show positive per-request charges alongside token rates.
- **Atomic single-transaction multi-entity onboarding and `expected_revision` provisioning safety**: Never implement multi-entity provisioning (such as creating a customer organization, `Default` workspace, owner sign-in credential, and initial trial credit, or creating an organization/workspace member with sign-in credentials) as sequential client-side mutations that can fail halfway and leave orphaned organizations or passwordless operators. Backend onboarding endpoints (`POST /api/v1/admin/customers` and `POST /api/v1/members` with optional `email` + `password`) MUST validate uniqueness and commit all rows inside a single PostgreSQL transaction (with `Idempotency-Key` replay), rolling back 100% on duplicate email (`409 registration_email_exists`) or validation errors. `PUT /api/v1/members/{operator}/password` MUST treat `expected_revision: 0` identically to `null` / omitted when provisioning an unconfigured member (`revision` becomes `1`) and return `409 registration_email_exists` (never generic `conflict`) when an email belongs to another account.
- **Ordinary 8-character password requirement across all surfaces**: Member, setup, registration, and administrator-provisioned passwords enforce a standard security threshold of **at least `8` Unicode characters and at most `1024` UTF-8 bytes** (`MIN_PASSWORD_CHARACTERS = 8`), preserving spaces and Unicode without imposing 15-character passphrase minimums or artificial character-class regex hurdles. Keep Rust storage, gateway handlers, OpenAPI schemas, SDK client checks, UI hints, and documentation synchronized to `8` characters.
- **Top-down causal form hierarchy and non-destructive per-entity state across modes**: Multi-mode creation and configuration dialogs MUST place the primary mode/type selector (such as Customer `Account type` `Personal account | New organization | Join organization`, `Credit mode`, or `Pricing input mode`) at the **top** of the form using explicit `aria-pressed` `<Button variant="outline">` choices before any mode-dependent fields — never buried at the bottom below a divider where switching modes mutates fields above the user's cursor. Forms spanning multiple semantic entities (such as an organization and a person/owner/member) MUST maintain independent state variables and distinct inputs (`organizationName` vs. `personName`), preserve all user-entered fields across mode switches without clearing or overwriting them, and pass `personName` (falling back to email prefix, never `organizationName`) when creating the owner or member identity.
- **Zero raw database, storage, or transport errors in product UI**: Never render raw SQL/PostgreSQL/ORM/driver strings (`SQLSTATE`, `PgDatabaseError`, `duplicate key value violates unique constraint`, `relation "..." does not exist`), internal storage jargon (`The record is unavailable or its state changed`, `Durable storage is unavailable`), raw HTML proxy pages (`<!DOCTYPE html>`), or raw browser fetch engine strings (`Failed to fetch`, `Load failed`) anywhere in the product UI, and never pass unlocalized English `error.message` strings into Chinese alerts or interpolated notifications. Backend `ApiError` mappings in `apps/gateway/src/error.rs` must classify database integrity/concurrency states into specific error codes with user-safe product copy, and Dashboard transport + shared UI primitives (`authenticatedFetch`, `ApiRequestError`, `route-data.ts`, `ui-locale.ts`, and `<AlertDescription>` backed by `apps/dashboard/app/lib/user-facing-error.ts`) must sanitize and localize all API, storage, and transport failures automatically.

## UX review delivery gate

For substantial new or changed user-facing workflows and actionable UX feedback, use the `ux-review` skill when available and complete its review before delivery. If the skill is unavailable, apply the requirements below directly; do not block on installation. Respect explicit review-only requests.

Review the complete user task and affected sibling surfaces: discoverability, configuration scope, terminology, input choices, loading, missing configuration, failures, permissions, save feedback, revisit and recovery. Place settings according to their scope; use recognizable choices instead of requiring users to recall internal codes. Keep persisted values separate from presentation and preserve historical data semantics. Fix shared causes and update dependent guidance and links together.

Implement and verify authorized corrections rather than ending with an acknowledgment, plan or list of recommendations. Inspect actual mature-product references and the final rendered desktop and narrow layouts, including changed menus/dialogs and keyboard interactions. Passing tests or a closed-state screenshot alone is insufficient. Do not report completion with a known major usability defect in the affected journey; continue fixing or identify the concrete blocker and unverified behavior. Do not expand this gate into unrelated redesign work or add unnecessary approval steps.

UX judgments must cite applicable rules from the skill's source-backed standards, with concrete pass/fail evidence. Functional correctness does not establish visual quality: separately inspect hierarchy, grouping, spacing, action emphasis and content density. Check intermediate desktop and split-pane widths with navigation both open and closed; measure actual content width and accumulated wrapper gutters rather than only checking phone overflow. Distinguish published requirements, design-system recommendations and Niu-specific constraints. Keep Admin Settings as the final sidebar item.

## UI change verification

For every UI change, run the product and inspect the rendered result in a browser at the affected route. Review both the visual hierarchy and the relevant interaction states; check a narrow viewport when the layout is responsive. Fix clipping, overflow, spacing, alignment, contrast, and inconsistent components before considering the change complete. A passing build or test suite alone does not verify UI work.

## Reference-led UI design

Implement visual changes directly with the installed shadcn primitives, existing Niu brand tokens, and inspected mature-product references. Verify the rendered result and interaction states in the browser. Do not introduce a mandatory external design-generation step or treat mock data and unsupported capabilities as product requirements.

This is mandatory for every UI task: do not invent a new UX pattern or visual layout. Borrow an existing, proven pattern from a mature product. For features comparable to OpenRouter, use OpenRouter as the default reference unless the user names another product. Inspect the actual relevant page and interaction states before editing; do not work from memory or call a loosely inspired redesign a faithful implementation.

Follow established patterns from mature products rather than inventing layouts based on personal design judgment. When the user supplies a product or page to copy, inspect the actual reference before implementation and treat its page structure, visual hierarchy, spacing, and interactions as requirements, not loose inspiration. Preserve Niu's brand tokens, shared components, and established navigation shell around the referenced content layout. Reuse existing components before introducing custom ones. Do not fabricate data or capabilities to imitate a reference.

Before delivery, compare the rendered result directly against both the reference and equivalent Niu pages at desktop and narrow widths. Fix visible deviations and inconsistencies within the authorized scope; do not merely describe them or wait for the user to point them out. If a departure is required by a concrete product or technical constraint, explain that constraint rather than silently substituting a new design. When no reference is supplied, inspect a relevant established product pattern before choosing a new layout.

## Navigation hierarchy

Account-wide Activity belongs in the account section of the workspace sidebar. Keep that destination selected on both the overview and logs tabs. Workspace Logs stays scoped to the selected workspace.

The shared header tab strip keeps its selected tab fully visible on direct entry, selection changes, and viewport resize. Scroll only the strip so page position and keyboard focus are preserved.

Pending settlement counts in Spending and Activity open request logs filtered by settlement, preserving the workspace and the counted period. All-time totals open without a date limit.

Pending settlement drilldowns preserve the source scope and filter by customer charge state before pagination, independently of execution outcome.

Financial report model counts use distinct active model aliases across Providers. Provider-by-model rows retain their individual financial amounts.

Closing an unchanged pricing editor restores focus to its opening control. Refresh prices after a confirmed publication or revision conflict, and keep the price list mounted on ordinary cancellation.

Returning from request details restores the inspected row, focus and loaded page depth for that log history entry. Restore only from workspaces that are still authorized.

Use a single left sidebar for primary navigation; do not add a separate outer product rail alongside the sidebar. Keep the brand mark and workspace switcher in the sidebar header, primary destinations in the main sidebar list, and Docs, Admin access (when authorized), and the account menu in the sidebar footer. For a feature that needs two navigation levels, use sidebar items for the first-level sections and tabs within the selected section for the second level. Tuck secondary, low-frequency, or scenario-specific capabilities into their parent feature's tabs or advanced sections rather than promoting them to top-level sidebar items. Use the installed shadcn Sidebar and Tabs primitives directly, preserve clear active states, and verify the hierarchy and access to both levels at narrow widths.

## Surface styling

Dashboard management pages use the full available content width between navigation and canvas padding. Never add a fixed page width, centered bounded canvas, or page-level max-width. Only the Generations chat reading column may retain a readable maximum width. Dialogs and individual form controls may use appropriate bounded widths. Apply this rule to design briefs and the shared design system.

Model lists use a directly visible filter field in the first toolbar row, alongside list actions; they are exempt from the secondary-search popover rule. Search is a secondary action outside Logs. Show a compact search icon that opens an installed shadcn Popover search panel; do not leave large search fields permanently visible in page or sidebar layouts. Keep active filters apparent on the trigger, preserve the query when closing, and support keyboard focus and dismissal. Logs may retain a directly visible search field. Search fields inside an already opened choice menu or dialog remain appropriate.

Use Manus as the reference for the shared visual treatment of agent-product surfaces. Prefer subtle solid background tones and spacing to separate navigation, content, and sections. Avoid repeated bordered cards and decorative shadows. Reserve elevation for floating panels, menus, and dialogs; retain meaningful input, focus, selection, and data-table affordances. Preserve Niu branding and use shared theme rules rather than page-by-page overrides.

## Status and list information

Request toolbar date controls show both selected bounds at phone widths. Let the controls wrap below the request count when the row is too narrow.

Search paginated audit history on the server before applying page limits. Match localized display labels, load further results only on request, and restore the first page when search is cleared.

Design management lists around the decision users need to make. Every column and status must distinguish meaningful outcomes or support a concrete action. Do not expose a backend field merely because it exists, or display universal labels such as “Configuration saved” on lists containing only saved records.

Keep API credential presence, configuration, current Provider and offer qualification, supply readiness, live upstream verification, and workspace selling eligibility distinct. An API key or enabled route does not establish sellable inventory. Derive supply readiness from current approved, active model/rate offers and their matching enabled routes and credentials. Customer selling prices and authorization remain workspace-specific. Show missing requirements and link to the relevant remedy; never infer a positive state when evidence is unavailable.

## Provider terminology

Use **Provider** consistently for model-supply businesses, upstream API services/adapters, offers, memberships, earnings and settlements. Preserve existing API, route and storage contracts, including legacy supplier-named identifiers.

## Internal identifiers

Never display internal GUIDs/UUIDs in product UI, including shortened IDs, secondary labels, tooltips, menus, dialogs, and raw-data panels. Use meaningful names, dates, or user-facing references instead. Keep internal identifiers in API contracts, routing, storage, and diagnostic logs; they are not user-facing content. Do not substitute an ID when a display name is missing.

## Readable product URLs

Use durable, human-readable slugs for named product resources in browser paths and query scopes, including workspaces, Providers, and API key detail pages. Call the public field `slug`. Generate suggestions from names, normalize whitespace and punctuation, and transliterate Chinese to lowercase pinyin without tones. Preserve user edits, handle collisions, and keep saved slugs stable across display-name changes. Keep UUIDs in existing API, authorization, and storage contracts; preserve old bookmarks with authorized resolution and canonical redirects. Do not derive a URL from private prompt content. See `docs/reference/readable-product-urls.md` for the route audit and remaining record-reference migration.

## Durable product data

The backend is the source of truth for saved product data, including Chat sessions, messages, responses, settings, and attachments. Browser storage may only be a disposable cache. Clearing it or using another browser must not lose saved data. Never replace backend persistence with browser-only storage as a shortcut.

## Commercial data boundaries

Workspace spending-limit feedback uses the parsed amount. Show the consequences of a valid limit only. On invalid submission, focus the amount field, associate its inline error, and clear the error when the amount becomes valid.

Rounded financial amounts and changes must expose their exact values to touch and keyboard users. Use a focusable amount button and a popover when precision is omitted.

Workspace spending labels identify the shared balance and the all-time workspace charge at their amounts. Show one funding action linked to account billing and keep workspace limits separately accessible.

Group grant history with customer inspection actions and place balance-changing actions after a menu separator. Apply this order in the directory and customer detail.

Provider purchase prices, upstream expenses, procurement budgets, and platform margins are confidential platform information. Never show them in customer workspace pages, Chat, Observability, usage reports, exports, or customer API responses. Customer billing and request costs mean customer-facing charges only; never substitute supplier cost when a customer charge is unavailable. Keep procurement controls in platform administration, and restrict providers to their own agreed rates and settlements. Enforce these boundaries in backend authorization and response serialization, not merely by hiding UI elements. Installation administrator access does not justify mixing procurement information into customer-facing workspace screens.

Zero-key generation sessions must disable the prompt, attachments, starter prompts and all submission paths. Keep prior drafts readable. Confirm key creation separately from sending a request. Aggregate duplicate empty notices for one collection and keep the recovery action beside the empty result. See the UI consistency standard.

Model mapping dialogs show a single title, the editable mapping fields and visible Cancel and Save actions. Keep catalog metadata and optional capabilities under advanced settings. Show video configuration for declared video output, unknown output, or an existing saved video configuration.

Switching between named workspaces in Activity preserves the reporting dates. Workspace-specific keys do not follow the switch, and the all-workspaces summary retains its all-time scope.

Tab navigation must preserve already available data within the same authorization and resource scope. A presentation-only tab change must not revalidate unrelated route loaders. Keep slow first reads and errors local to the affected panel. Verify both cold activation and return visits with browser frames.

Workspace users discover models in one catalog. Platform administrators manage upstream Provider credentials. Never present internal funding classifications as model sources or imply that workspace users supply upstream keys. Workspace API keys authorize access to Niu.

Keep the MCP installation dialog focused on installing the server in the current client. Put task examples in the host plugin usage guide and request authorization only when the user starts a task that needs it.

Display API key last use as localized relative time in the directory and detail view. A recorded null displays “Never used” (从未使用). An omitted timestamp displays “Unavailable”.

- **Inspect the evidence behind a commercial decision.** Platform price comparisons show matching selling and purchase rates, units, input-token bands and supply source. Keep historical selling revisions secondary to current comparisons. Display realized margin only with sufficient coverage. Show customer trial terms separately from upstream plan descriptions and keep procurement rates within platform administration. Protect unpublished price edits when dismissing the editor.

## Decision-focused interface copy

Use field labels, units, comparable values and action names to make workflows clear. Remove introductions that repeat a title, describe visible controls or explain unrelated product behavior. Keep concrete errors, prerequisites and irreversible consequences at the affected action.

New text price and credit tariff menus use the registered route’s text eligibility. Missing media price specifications alone never establish eligibility. Inspect route pool candidates and upstream modality metadata even when a public alias hides the underlying model name.

Unresolved financial report entries link their public request reference to the owning workspace log when that workspace is accessible. Older responses without scope remain readable.

Keep the financial reporting cutoff fixed while inspecting report tabs and model details. Refreshing the report advances the cutoff. Opening unresolved items must preserve the reporting interval and focus the destination heading.

Standard price directories show the comparable unit spread and billing unit alongside selling rates. Identify partial quote coverage, reserve publication timestamps for price details, and keep realized profit in financial reports.

When a price comparison already identifies the model, label its quotes by provider and include the upstream route only when it differs from the displayed model or the provider name is missing.

Promotion lists keep dates, scope, and actions visible when a quote is expanded. Give the comparison the full row width inside the dialog at desktop, tablet, and phone sizes. Promotion terms show changed rates and media billing terms first, with the original and resulting schedules available on demand. Expand terms in the selected promotion row and associate the toggle with its details.

On pricing tabs, identify the mode used for billing independently of the selected tab. Browsing an inactive schedule must not imply that a publication or preparation job is running.

When an explicit pricing tab is open, keep both tab destinations available across navigation and reload, including before a credit unit is configured.

A full-page empty state fills the available route height whether mounted directly in the route body or inside a list wrapper.

Workspace activity summaries keep the workspace, request count and charge visible at every viewport width. Long workspace names and charge amounts wrap within their cells.

Organization and workspace creation derive the address from the name. Preview the organization settings or workspace destination and expose identifier constraints when editing the address.

Upstream incident notices and their polling belong on the administration overview and supply management routes. Keep customer, registration, pricing and other unrelated tasks free of this alert.

Registration queue links retain the selected review status on reopen and browser Back. Preserve unrelated query parameters when switching status.

Tiered price forms focus the first invalid token threshold on submit and recompute the next threshold when its preceding boundary changes. Range previews show an em dash for an unsupported endpoint or a lower bound that repeats or precedes the previous tier.

Tariff editors submit the revision observed when opened. On a revision conflict, preserve the draft, prevent stale resubmission and refresh the current tariffs for inspection.

Purchase comparisons identify the selling rate as standard or promotional in both desktop headers and mobile field labels.

Price editors show the billing unit and quantity basis in titles or field labels. Surface decimal precision limits when an amount needs correction.

Pricing editors show a single decision footer. When confirming draft dismissal, focus Keep editing, offer Discard changes, and prevent publication until editing resumes.

When a pending model lookup can replace a pricing form with prerequisite actions, keep the draft controls disabled and cancellation available until the lookup settles.

When a mobile sheet opens a separate dialog, hand off focus after the sheet closes. Immediate dismissal of the dialog must return focus to its original action in the reopened sheet.

Routing forms open on the rule name. Keep priority and weight ranges with their advanced fields and preserve their values across disclosure changes.

Provider analytics shows one empty state when all reported usage, balance and payment lists are empty. Preserve available figures when only some lists are empty.

Provider model directories size rows to their available container. Keep model identity, status and row actions visible together, including inside the model browser. Secondary actions belong in the row menu.

Promotion lists keep dates, scope, and actions visible when a quote is expanded. Give the comparison the full row width inside the dialog at desktop, tablet, and phone sizes.

Show the customer charge state once per request-detail field. Reserve secondary text for distinct information such as a refund or unresolved settlement.

Admin report request inspection stays inside the active report sheet. Preserve report filters, the loaded list and keyboard focus when inspecting matched or unresolved requests.

Model economics distinguishes incomplete records from operator tasks. Keep net revenue, recorded supplier payables and net contribution together, and place request evidence inside the report.

Organization and membership management belong in the account navigation alongside activity and logs. Keep MCP installation in onboarding. Sidebar destinations open navigable product areas.

Name navigation destinations for the entity users manage and tabs for their tasks. Verify that permissions, amounts and logs match the selected scope. Keep default views limited to information and actions needed for the current decision.

In entity overviews, use the entity name as the visible heading. Keep actions next to the name or list item they affect at wide and narrow widths. Place occasional actions for other entities in the page menu.

An organization overview shows recent activity across its visible workspaces and a comparable workspace breakdown. Derive totals and rows from the same period and scope; suppress incomplete totals instead of reporting zero.

Organization surfaces display the saved organization name, using “Default organization” for the legacy seeded name “Personal workspace”. Personal billing classification and technical slugs do not establish member scope or replace custom organization names. Verify identity across overview, members, workspace selection and invitations.

A global section shared by the framework and data routers declares its navigation handle in its route module so direct loads and in-app navigation resolve the same scope, title and breadcrumbs.

Filtered operation directories must scope the active detail and request runner to a visible result. A zero-result filter removes the runner. Clearing the filter restores the prior explicit selection when available.

Provider preset connection actions require a loaded configured-Provider directory so existing integrations cannot briefly appear as new choices.

Catalog controls, results and counts must follow the current URL on same-route navigation and browser history traversal. Model detail return links preserve catalog search, filters and sort in their destination URL. Opening the bare directory restores its defaults. API Explorer search and group filters also travel in its URL so reload, sign-in and return from an operation reference restore the visible request. Customer directory search and type filters must survive opening a customer, inspecting detail tabs and returning through browser history or the parent breadcrumb.

Request log search must survive a reload. Opening a request from a log creates one browser history entry; inspecting its neighbors replaces that detail entry. Back and dismissal return to the same filtered log. Direct and unavailable detail links provide in-place recovery even without a prior list entry. A row's model button and the row itself are distinct keyboard openers: activate the detail once and return focus to the control actually used. Request status text, including the HTTP status, and the full timestamp under the model name must wrap within their cells on narrow screens.

Workspace base rates with only model, input and output columns must fit a 320px phone. Keep the accessible pricing explanation outside the scrolling table so it remains readable even for wide multi-category tariffs.
