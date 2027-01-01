# Niu UI & Interaction Consistency Standard


Model cards and details identify pending live verification and upstream failures separately from missing prices. Show pricing actions only for explicit price issues.

Directory search includes the status text displayed in the active language. Responsive tables that turn records into stacked lists keep separators between records and remove inherited cell borders within each record.

A model-specific trial URL keeps its composer and matching unsent draft through a reload. Only an explicit saved-session destination can override that model intent with a conversation.

Standalone catalog detail pages provide a level-one heading identifying the model or its unavailable state. Embedded details retain the heading hierarchy of their parent shell.

Catalog modality filters, card tags, and detail facts fall back from empty catalog modality arrays to structured model `capabilities` or `architecture` metadata so native-protocol routes remain discoverable. Model detail quickstart snippets expose only the protocols supported by that model, emit native endpoints (such as `POST /v1beta/models/{model}:generateContent` and `GoogleGenAI` for native Gemini routes), and suppress OpenAI chat previews on native-only routes without `chat_completions`. Generic API key setup dialogs keep the full multi-protocol quickstart tab set.

Label downloadable API contracts by their audience when the adjacent reference covers a broader set of operations.

Programmatic dialogs restore keyboard focus to the control that opened them. If saving removes the opener, restore focus to an available control in the same directory.

Collapsed off-canvas sidebars exclude their controls from keyboard navigation. Opening a desktop drawer from its controlling button moves focus into it. Dismissing the drawer returns focus to the opener. Compact icon rails remain operable.

Authentication detours preserve the approved sign-in destination. Field validation focuses and identifies the invalid input, and editing that field clears its validation notice. Authentication header resources and preference menus stay reachable at 320 CSS pixels in both languages.


This document defines the mandatory, product-wide UI and interaction standards for the Niu dashboard. Every new or modified page, dialog, menu, composer, and status surface must conform to these rules so the product looks and behaves as one coherent system rather than a collection of ad-hoc overrides.

In narrow headers, truncate the parent breadcrumb before clipping a short current page title. When the parent and separator are hidden on mobile, give the current title the full breadcrumb width. Keep the workspace picker and page actions reachable. In nested workspace views on phones the brand already links home. Retain the picker, section link, separator and current title without overlapping text. Check their individual bounds even when the page fits the viewport.

## 1. Visual System & Semantic Tokens

- **Single token source**: Define brand, surface, text, border, and elevation tokens in [`branding/tokens.css`](../../branding/tokens.css) and import them in [`apps/dashboard/app/styles.css`](../../apps/dashboard/app/styles.css) alongside [foundation styles](../../apps/dashboard/app/styles/foundation.css). Never hardcode one-off hex colors in feature stylesheets or JSX.
- **Brand primary & contrast**: Primary actions use burnt orange-brown (`#B3471A` light / `#B84B1C` dark) with warm near-white foreground (`#FFFBF7`) for crisp readability. On dark surfaces, text links and inline error copy use `--primary-ink` and `--destructive-ink` rather than low-contrast button fill tones.
- **Warm-stone surfaces & subtle separation**: Follow Manus-style surface restraint — separate navigation, canvas, and sections with subtle solid background tones and spacing (`#FAF9F7` / `#F3F1ED` light, `#191716` / `#221F1D` dark) rather than repeated bordered cards or decorative shadows. Reserve elevation (`--shadow-composer`, `--shadow-panel`) for floating composers, popovers, menus, and dialogs.
- **Canvas watermark** — Use only the seven solid blades of the Niu mark in `apps/dashboard/app/assets/canvas-swirl-motif.svg`. Crop the SVG close to the blade tips so the oversized motif extends beyond the viewport edges. Keep each blade uniformly tinted. Omit outlines, rings, gradients, framing rectangles and extra curves. The CSS mask takes its faint color from the theme’s `--canvas-motif-ink*` tokens. Entry, loading and standalone error screens share one composition. Size the lower-left mark to the viewport width (up to 1680 px) and let it extend even further on phones. Crop at the screen edges and keep a lighter echo at the upper right. The sidebar, mobile drawer and public model catalog use a single cropped corner. Target the drawer via `.niu-workspace-sidebar-mobile` and preserve its fixed positioning. The shared Sidebar overrides the Sheet slot. Keep elevated work surfaces and printed pages clear of the motif.
- **Sidebar hierarchy**: Active navigation items use a clear, unmistakable fill (`#E8E3DC` light / `#2F2A26` dark) with medium-semibold ink (`--sidebar-accent-foreground`).
- **Concise Chinese labels**: Use the shortest unambiguous Chinese noun or verb for navigation, buttons, field labels, statuses, and headings. Do not retain qualifier phrases already established by the section, icon, or entity name (`在对话中试用` → `试用`; `外观与语言` → `外观`; `成员管理` → `成员`; `额度与充值` → `额度`; `保存更改` → `保存`; `版本发布说明` → `发布说明`). Keep entity, authorization, scope, and financial terms intact, and keep the English label coherent with the Chinese action. Explanatory and metric labels stay complete when the short form would be ambiguous (`可用余额`, `账面余额`, `请求预留`, `已关闭`).

Account-wide Activity belongs in the account section of the workspace sidebar. Keep that destination selected on both the overview and logs tabs. Workspace Logs stays scoped to the selected workspace.

The shared header tab strip keeps its selected tab fully visible on direct entry, selection changes, and viewport resize. Scroll only the strip so page position and keyboard focus are preserved.

Empty workspace Logs and Usage link writers directly to key creation when no key is active. Readers see the missing prerequisite without a mutation action. Filtered empty results offer filter recovery.

Customer and API key directories keep their primary creation action visibly labeled at every width. The key directory shows one creation action even when an active filter hides historical keys.

Pointer hover, keyboard focus and scrolling across links must never fetch the full workspace key directory. Key list prefetch uses the same first page as the route loader with all statuses and a limit of 50. Preserve the selected status when following the next cursor. Key detail data loads on navigation. The loader and detail view share one masked, workspace-scoped lookup for the exact readable link. Never download the directory to resolve a key, including on refresh, revoked or missing links. Keep reveal and replacement secrets separate from lookup data and discard them when the target changes.

Key creation and rotation use the same durable request identity in every view. After an ambiguous reply, look up that request before offering a retry. Link to the saved key after recovery. A masked replay must never trigger an automatic replacement or secret reveal.

## 2. Stable Dialog Frames & In-Control Loading

- **Stable modal frame across sections**: A global Settings dialog must keep the same outer size across every section. Never measure the active section and resize the dialog (the frame will jump when users switch tabs); group sparse content with dividers and section headings inside the fixed frame, and scroll only the content region. Never render a visible global title bar or lead strip inside the modal; keep the dialog title screen-reader-only, reserve top space for the floating close control, and render section-specific actions only when present. About uses one centered identity/resource composition rather than stretching sparse content across the frame or pinning legal links to the bottom.
- **Never collapse a dialog while loading secondary data**: When a dialog opens and needs to fetch choice options, saved roles, or secondary metadata, keep `DialogHeader`, form/detail structure, helper slots, and `DialogFooter` stably mounted (`0px` frame jump).
- **Show loading in place**:
  - For dropdown/choice fields whose options are loading, keep the field and trigger mounted with `aria-busy="true"`, a spinner icon (`IconLoader2` with `animate-spin`), and a clear loading label inside the trigger and/or menu.
  - For detail dialogs whose primary record is already known (such as member details), render the record immediately and scope the loading/retry state strictly to the pending section (e.g., the Role selector), never replacing the entire dialog with a generic skeleton.
  - For data-table dialogs (such as capacity inspection or archived sessions), render `TableSkeleton` inside the table slot on initial open (`rows.length === 0`) and keep existing rows visible during refreshes while reflecting busy state on the refresh/pagination button.
- **Modal discipline & field rhythm**:
  - Every page-level create, edit, rename, limit-setting, and destructive confirmation action opens an installed shadcn `Dialog` with bounded scroll and restores focus via `onCloseAutoFocus`. The shared `DialogContent` supplies the default `max-h-[90dvh] overflow-y-auto` frame, `DialogHeader` reserves the close-control gutter, and `DialogTitle` uses CJK-safe `leading-snug`; call sites only override these defaults for a concrete tighter bound or an intentional flex/inner-scroll layout.
  - Never nest a `Dialog` inside an already-open modal; keep secondary confirmations inside modals inline.
  - Every labeled form field pairs `<Label>` (which uses `leading-snug` so CJK glyphs never clip or touch controls below) and its input/trigger inside an explicit `grid gap-2` (or `space-y-2`) container. A global zero-specificity CSS safeguard in `foundation.css` also enforces `display: grid; gap: 0.5rem;` on any unspaced block container holding a visible `<Label>` inside forms, dialogs, and popovers.

- **No trailing arrow icons in button labels**: Action buttons and button-styled links never append a diagonal arrow or external-link glyph after their label. Use a leading meaningful icon, no icon, or a trailing `ChevronRight` for directional navigation; external links keep the external affordance in the leading icon or accessible name.
- **Transparent top navigation bars at rest, frosted glass on scroll**: Sticky/fixed top navigation bars (`.public-header`, Starlight `header.header`, `.public-models-topbar`, and `.dashboard-page-header`) must render completely transparent when unscrolled (`background: transparent`, `backdrop-filter: none`, `box-shadow: none`, and transparent bottom border unless hosting active header section tabs) and switch to frosted glass only when scrolled (`scrollY > 8` / `scrollTop > 8`: `68%–72%` translucent `--background` + `saturate(180%) blur(20px)` + subtle bottom hairline).
## 3. Uniform Choice, Header & Toolbar Controls

Legacy platform settings URLs open the matching tab in the shared settings header. Keep unrelated query parameters and fragments when redirecting.

Request toolbar date controls show both selected bounds at phone widths. Let the controls wrap below the request count when the row is too narrow.

Search paginated audit history on the server before applying page limits. Match localized display labels, load further results only on request, and restore the first page when search is cleared.

- **DropdownMenu only**: Never use native `<select>` / `<option>`, shadcn `Select`, or custom dropdown abstractions. Compose shadcn `DropdownMenu`, `DropdownMenuTrigger`, `DropdownMenuContent`, and `DropdownMenuRadioGroup` / `DropdownMenuRadioItem` (or `DropdownMenuCheckboxItem`) directly, keeping the selection check on the right aligned with standard items.
- **PageHeader vs. Toolbar division**:
  - Place page-level primary creation/publish actions and the page refresh button in `PageHeader`'s right action slot — never drop primary page actions into a disconnected mid-page row beneath an alert banner.
  - Standardize every page-level refresh control in `PageHeader` as an icon button: `variant="ghost" size="icon-sm"` with `aria-label`, `title`, and `animate-spin` while loading.
  - Never duplicate a sibling `Tabs` destination as a button in `PageHeader` (e.g., when `[Usage | Billing and rates]` tabs are present, do not repeat a `Billing and rates` button in the header).
  - Match the `PageHeader` route title to its active sidebar section name, and avoid repeating the active tab's label verbatim as the first inner card heading.
- **Spatial mapping for panel toggles**: Controls that open or close a **left** drawer/sidebar (such as Generations `Sessions` history) sit on the **left** side of the toolbar adjacent to the title; controls that open **right** panels (`Assets`, `Context`) sit on the **right**.
- **Single primary CTA per view or checklist**: Within a toolbar or setup checklist, at most ONE button carries primary (`variant="default"`) emphasis (the primary creation action or the next blocking step); all remaining steps use `variant="outline"`.
- **Identical toolbar actions share one component**: Sibling modes MUST use the exact same component and interaction pattern for equivalent toolbar controls.
  - Across Generations (`Chat`, `New Video`, and `Video Session`), the top-right API key selector MUST use [`GenerationKeyPicker`](../../apps/dashboard/app/features/generations/GenerationKeyPicker.tsx) (`DropdownMenu`-based, immediate single-click switching, in-place loading indicator, cross-workspace switching, and `Manage keys` / `Create API key` actions).
- **No premature primary CTA flashing**: Toolbar selectors and recovery buttons MUST stay neutral (`variant="outline"`) while initial data is loading. Only apply primary emphasis (`variant="default"`) after a missing or invalid state is confirmed (`!loading`).

- **List readability and action affordance**: Management lists must not hide a decision-critical field in a truncated fixed column. API key rows expose model access, limits, expiry, status, and last use in a responsive row/list with no horizontal scrolling; multi-model access may use a keyboard-accessible popover, and model trial actions must look like actions (button/link with affordance), not metadata text.

Registration review rows keep the applicant identity and available decision actions readable without horizontal scrolling across desktop, tablet and phone widths.

## 4. Unified Input & Composer Controls

- **Single shared composer across all Generations modes**: `Chat`, `New Video`, and `Video Session` MUST all render [`GenerationComposer`](../../apps/dashboard/app/features/generations/GenerationComposer.tsx) and [`GenerationComposerCover`](../../apps/dashboard/app/features/generations/GenerationComposer.tsx) with identical geometry (`max-width: var(--generation-reading-width)`, `20px` radius, `54px` minimum textarea height, `36px` bottom toolbar, and `36×36` circular submit button).
- **Never block an input control with a loading cover**: Input composers are interactive surfaces, not data feeds. Never cover a composer with `"Loading…"` overlays; put loading indicators in the transcript, result card, or catalog region where data is actually fetched.
- **No unsolicited disclaimers or draft noise**:
  - Do not inject unsolicited provider-billing notices or `"Estimate unavailable"` strips inside the composer. Show billing/estimate rows only when a concrete priced quote is present or when an explicit confirmation dialog requires disclosure.
  - Never show `"Saving draft before leaving…"` or `"Loading saved draft…"` notices on clean session switches when the user has not edited the current draft.
- **Clear missing vs. invalid key states**:
  - When a workspace has no active key or no selected key, render a single compact `.composer-key-banner` inside the composer header with a direct CTA (`Create API key` or `Choose API key`).
  - When an explicitly referenced key is invalid, revoked, expired, or IP-restricted, render a single-surface `<GenerationComposerCover>` with recovery actions — never stack competing double banners above and inside the composer.

After a registration queue refresh or review decision, the queue, customer tab and navigation badges reflect the same pending count, including zero.

## 5. Structured Loading, Empty, and Error Surfaces

Pending settlement counts in Spending and Activity open request logs filtered by settlement, preserving the workspace and the counted period. All-time totals open without a date limit.

Pending settlement drilldowns preserve the source scope and filter by customer charge state before pagination, independently of execution outcome.

Financial report model counts use distinct active model aliases across Providers. Provider-by-model rows retain their individual financial amounts.

Closing an unchanged pricing editor restores focus to its opening control. Refresh prices after a confirmed publication or revision conflict, and keep the price list mounted on ordinary cancellation.

Returning from request details restores the inspected row, focus and loaded page depth for that log history entry. Restore only from workspaces that are still authorized.

- **No raw unstyled loading paragraphs or visible skeleton captions**: Never render bare `<p role="status">Loading…</p>` in pages or dialogs, and never render visible `"Loading…"` / `"正在加载…"` captions above skeleton shimmer bars. Use `TableSkeleton`, `FormSectionSkeleton`, `ListRowsSkeleton`, `CardGridSkeleton`, or `WorkspaceShellSkeleton` (from [`PageSkeletons.tsx`](../../apps/dashboard/app/components/PageSkeletons.tsx)) with `<span className="sr-only">{label}</span>` so screen readers receive `role="status"` announcements while sighted users see clean shimmer geometry. Overview and checklist surfaces (`/admin`, `/workspaces/:workspace`) must gate zero-resource `"Action needed"` / `"Admin setup"` warnings until their snapshot or catalog load settles, and `<Navigate>` call sites must never pass inline object literals (`state={{ ... }}` or `to={{ ... }}`), which restart React Router transitions in an infinite loop.
- **Quiet, card-free, vertically centered empty placeholders**: Never wrap empty list/table/sidebar placeholders in bulky rounded `bg-card` or `bg-muted` card slabs or decorative shadows. `<Empty>` stays transparent (`bg-transparent`, `border-0`, `w-full`) across full-width management pages, dialogs, embedded cards, and sidebars so it sits naturally on its host surface while spanning `100%` of the available width. Full-page empty states center vertically in the remaining canvas height through the shared `.empty-region` / route-level `[data-slot="empty"]` flex rules in `apps/dashboard/app/styles/surfaces.css` (never pinned to the upper half with a hardcoded `min-h` cap) and maintain relaxed proportions (`gap-5`, `text-base font-semibold leading-snug` title, `max-w-[36rem]` `text-balance` relaxed 14px description, `max-w-xl` action bar with uniform button heights and clear primary/secondary/tertiary hierarchy so desktop actions sit comfortably on a single row). Narrow sidebars and rails (such as Generations `Sessions`) override with compact padding and an unboxed muted icon (`EmptyMedia` default variant) rather than a boxed icon tile. Keep sibling configuration sections consistent with their surrounding `bg-card` peers. Standalone public catalog pages inherit the same available-height canvas for missing models and empty search results.
- **Sibling first-run parity**: Sibling creation surfaces in Generations (`Chat` and `Video`) share the same centered mode switcher (`Chat` / `Video`), heading scale (`.playground-first-run-heading`), and `.playground-starters` / `.playground-starter` card grid (`<strong>` title, `<span>` summary, trailing arrow icon).
- **Never leak internal IDs**: Never render UUIDs/GUIDs in UI labels, tooltips, badges, dialogs, or error notices.

Customer access lists expose one setup action in the tab content. Keep balance policy with billing and describe an empty member list in terms of members.

Customer access lists retain workspace links, member roles and workspace scope on narrow screens. Show labeled values within each row without horizontal scrolling.

A filtered registration queue with zero results shows the relevant empty title. Omit raw submission URLs and generic audit explanations.

## 6. Primitive & Stylesheet Hygiene

- Use installed shadcn primitives (`Button`, `Input`, `Textarea`, `Checkbox`, `Label`, `Dialog`, `DropdownMenu`, `Popover`, `Sidebar`, `Tabs`, `Card`, `Badge`, `Alert`, `Table`, `Tooltip`) directly without parallel wrappers.
- Delete superseded legacy CSS classes immediately when migrating a feature to a shared component (e.g., no dead `.video-composer*` rules once unified onto `GenerationComposer`).
- Keep full-width management canvases without page-level `max-width`; reserve readable column widths strictly for the Generations transcript and composer.
- **One design layer**: Shared page gutters, header-tab placement, dialog framing, title leading, close-control space, and surface tokens belong to the shell, global stylesheet, or installed primitives. Feature code composes those defaults with tokens and utilities; it must not hand-build a parallel surface, re-declare the same dialog `max-h`/`overflow` per call site, or add a page-specific CSS patch to correct a primitive. When several pages need the same visual behavior, fix the owning primitive/global rule once and remove the local overrides.
- **Model card identity** — Public and workspace model cards pair the bundled developer logo with a readable, wrapping title. Use the neutral mark for unknown developers. Keep the exact API ID visible once and omit descriptions that only restate the name. Preserve pinned names and leading zeroes in snapshot labels. Resolve duplicate titles across the full catalog before filtering, using versions or route qualifiers so each route stays identifiable in search, details, pricing, and the model picker. Group input and output formats separately from feature badges and keep prices and limits readable on narrow screens.
- **Responsive multi-column catalog grids**: Full-width canvases must distribute browsable item directories (such as the public and workspace Models catalog and `CardGridSkeleton`) into a responsive multi-column card grid (`repeat(auto-fill, minmax(min(100%, 352px), 1fr))`) with equal-height cards and a consistent 3-tier vertical rhythm (header with icon + title + capability tags, clamped body summary, bottom-aligned pricing/context + action footer) rather than cramping cards at sub-300px widths or stretching individual model cards across the full desktop width. Evaluate spatial ergonomics, scan density, and visual balance across desktop, ultrawide, tablet, and mobile viewports during every review.

## 7. Delivery Verification Checklist

Before marking any UI change complete:

1. **Automated gates**: Affected Vitest suites, TypeScript checks on touched files, public-boundary check, module-size baselines, and `react-router build` pass.
2. **Real browser inspection**: Inspect rendered pages and interactive open/loading/error states in Chromium across:
   - Desktop Light (`1440×900`)
   - Desktop Dark (`1440×900`)
   - Narrow mobile (`390×844`)
3. **Zero regressions**: Verify 0 horizontal overflow, stable dialog/menu heights across loading -> loaded transitions, consistent sibling dimensions, and accessible contrast.

### Empty collections and generation prerequisites

Center a single empty result in the remaining page or pane below its controls. Keep one recovery action when several sections describe the same missing data. Keep dates and active filters reachable. Show separate sections for independently populated, loading or failed results.

Dashboard conversations use authorized workspace access without asking for a workspace API key. For a generation path that genuinely requires a separate credential, enforce that requirement on that path alone. Recheck authority and payer before dispatch. Preserve current unsent input on loss of access, guard the last copy and distinguish revocation from a temporary outage. Hide previous server content. Never auto-send on recovery or move a draft to a different payer. See [the first conversation](../product/provider-onboarding.md#from-confirmation-to-the-first-answer).

Documentation interactive surfaces (including `/docs/api/rest/<operation>/` Try-it panels and `/docs/api/explorer/`) must render natively inside the unified Starlight sidebar and header shell using installed shadcn primitives and scoped CSS. Never embed unscoped third-party full-viewport API viewers (such as Scalar) or hide `.sidebar-pane` on documentation subroutes, which breaks layout continuity and bleeds global styles across client-side transitions.

On top-level dashboard pages partitioned by primary section tabs (including `ShellSectionTabs` workspace/activity groups such as `General | Guardrails | Events`, `Models | Routing | Evaluations`, and `Usage | Spending | Statements | Rates`, as well as admin pages such as `Customers | Registrations`, Platform Settings, Connection Incidents, Payments, and multi-mode Standard Pricing), promote the line `<TabsList>` directly into the top header bar (`#dashboard-page-tabs`), aligned flush with `.page-content` through the shared `--page-gutter` token (32/24/16px) and grounded by a subtle hairline bottom border, replacing the redundant static header title/breadcrumb while keeping an accessible `sr-only` `<h1>`. Below the desktop rail breakpoint (<=959px) the header gains a navigation toggle, so tab strips MUST wrap onto their own full-width 40px row; never let a 56px tab trigger overflow a padded 56px header row. Resolve header portal hosts in `useLayoutEffect` with an inline SSR fallback, never by reading `document` during render, and never render a second local copy of shell tabs conditionally. Never stack two rows of horizontal tabs on top of each other: exclude entity detail subroutes from `ShellSectionTabs` (preserving interactive parent breadcrumbs), and place secondary inspection/history flows (such as Guardrails `Blocked requests` and `Policy history`) as top-right header actions opening single-level dialogs with in-dialog detail subviews rather than a second horizontal tab bar.

Dialog utility buttons (such as Refresh or Load more) must never stretch full-width inside `DialogContent` CSS grids; place refresh triggers as compact icon actions alongside `<DialogHeader>` and footer buttons in `<DialogFooter>`. Pricing history dialogs must label publication notes explicitly (`Publication note:` / `发布备注：`), surface below-cost and `$0.00` warnings inline, and text standard price editors must require explicit confirmation before publishing a `$0.00` customer rate. Standard Pricing tables must surface live Provider supply readiness (`Active supply · <Provider>`, `Supply inactive`, or `No active supply`), sort active-supply models first, and provide a `DropdownMenu` supply-status filter rather than mixing unsupplied historical price rows indiscriminately with active sellable inventory.

Provider details lead with masked keys, usable models and the applicable purchase schedule. Show real readiness and account scope. Keep settlement history accessible from the same context. Keep procurement out of the customer workspace, including its API responses and exports.

Never hijack the Provider **Models and costs** directory with a temporary single-model receipt page (such as "Verification results" hiding every other model or duplicating counts in a heading, subtitle, and bordered disclaimer). Keep the full list mounted with a dismissible inline status strip (plus concise **`Try`** (`试用`) when callable or an optional batch filter toggle for multi-model operations), highlight the affected row subtly, hide search when only one row exists, collapse identical OpenRouter reference prices behind a keyboard/touch provenance `Popover` instead of repeating the same rate line three times, promote `Refresh` (`variant="ghost" size="icon-sm"`) and primary/overflow actions into `PageHeader`, cap visible controls per key/model row at two actions plus a `⋯` `DropdownMenu`, and place the back-navigation header at the top of `Procurement agreements` / `Media pricing` sub-views.

Provider detail has four destinations for models and costs, API keys and health, usage and settlements, and settings. Keep /models, /keys, /usage and /settings independently addressable and preserve incident and model focus. Use one model picker and cost editor. Show current source, currency and billing dimensions before confirmation. Never substitute a static browser price list for a channel quote. For direct connections, preview the same service-specific text rates used during onboarding, including currency, cache write ceilings and context bands. A matching protocol or hostname substring cannot establish a pricing source. Keep API key dialogs scoped to the selected Provider and preserve its adapter and endpoint. Distinguish missing credentials, missing prices, disabled routes and verified availability. Provider management has no Members tab.

Only custom integrations can require manual model mapping. Keep it out of preset setup. Custom mapping dialogs show a single title, the editable mapping fields and visible Cancel and Save actions. Keep catalog metadata and optional capabilities under advanced settings. Show video configuration for declared video output, unknown output, or an existing saved video configuration. Use **Use** (`使用`) for normal workspace calls. On model catalog cards and detail pages (`ModelTable`), use concise **`Try`** (`试用`) for single-workflow trial actions (disambiguating `Try chat` / `Try video` only when a single model exposes both simultaneously) rather than verbose `"Try in Chat"` (`在对话中试用`), `"Try in Video"` (`在视频中试用`), or `"Open Generations"` (`打开多模态生成`), preserve distinguishing date suffixes (`disambiguatedCatalogTitle`) when dated and undated sibling variants coexist, reserve **`Not published`** (`未发布`) strictly for genuinely uncallable commercial models (`callable === false`, with zero trial links), and never stamp `"Capabilities not published"` (`能力未发布`) on callable models.

Switching between named workspaces in Activity preserves the reporting dates. Workspace-specific keys do not follow the switch, and the all-workspaces summary retains its all-time scope.

Tab navigation must preserve already available data within the same authorization and resource scope. A presentation-only tab change must not revalidate unrelated route loaders. Keep slow first reads and errors local to the affected panel. Verify both cold activation and return visits with browser frames.

Show video prompt examples only when the composer can accept them. Keep prerequisite actions next to the new-video heading.

Workspace users discover models in one catalog. Platform administrators manage upstream Provider credentials. Never present internal funding classifications as model sources or imply that workspace users supply upstream keys. Workspace API keys authorize access to Niu.

Verify the customer catalog after staging supply qualification. Temporary upstream connections must be inactive after the review, and their test aliases must be absent when the customer reloads the model list. Retain historical request attribution.

Keep the MCP installation dialog focused on installing the server in the current client. Put task examples in the host plugin usage guide and request authorization only when the user starts a task that needs it.

Display API key last use as localized relative time in the directory and detail view. A recorded null displays “Never used” (从未使用). An omitted timestamp displays “Unavailable”.

Do not partition navigation, settings, billing, or Provider setup into `"Internal use"` vs. `"Resale"` modes. Represent self-use and internal postpaid accounts via `unlimited_credit` (`无限授信`), exposing three explicit `aria-pressed` choices (`Prepaid ($0)` / `Credit limit` / `Unlimited credit`) in `CreditEditor` and suppressing `Insufficient funds` alerts on `unlimited_credit` accounts. Keep default Standard Pricing aligned at or above Provider purchase rates across all 5 text dimensions (`prompt`, `completion`, `cached_prompt`, `cache_write_prompt`, `reasoning_completion`) and all `context_tiers` (honoring null-fallback semantics via `floorSellingScheduleToPurchase` and conservative max-rate upstream extraction), provide a `Below purchase cost` filter + 1-click bulk alignment dialog on `/admin/pricing` and live below-cost warnings inside `TextStandardEditor` and the model cost editor, and never emit `below_cost` (`Below purchase cost`) warnings when unit rates are equal (`100%` no discount) or when active supply is absent. For active supply with comparable rates, use the exact saved selling and purchase amounts in each band. A zero selling rate against a one-nanounit purchase rate has a negative unit spread.

A shared Provider connection must preserve the requested funding boundary. Omit direct ownership fields for new connections and reject unsupported owner intent before saving or discovering models. After a grant correction or a credit policy change, every gateway must report the committed funding status on the next read. Keep setup eligibility, spendable balance and online payment availability separate.

Non-spending workspace configuration and inspection (creating/editing API keys, configuring guardrails/limits/routing/evaluations/events, reading billing/rates/history) MUST remain usable even when online checkout is unconfigured; gate only actual model invocation and paid dispatch on payment readiness, surface localized funding alerts on customer workspaces (`WorkspaceFundingBanner`), and surface unmistakable blocked-account banners, per-row badges, filters, and 1-click funding actions in Admin Customers (`/admin/customers` and `/admin/customers/:id`) and post-approval registration review.

Never silently disable a confirmation checkbox or primary submit button without an adjacent blocker explanation and clickable recovery actions. On `/connect`, use one unified centered panel (`max-w-[600px]`) inside the `.dashboard-login` shell, preflight workspace model availability upfront, default to discovery only with a 30-day lifetime (supporting up to 365 days or non-expiring until revoked), and whenever 0 models are available or permissions block approval, offer direct clickable exits (configure models/Providers in a new tab, re-check available models, continue without model calls, and switch account preserving `?code=`).

Multi-mode creation and configuration dialogs MUST follow top-down causal order: place the primary mode/type selector (such as `Account type`: `Personal account` / `New organization` / `Join organization` in `CreateCompany`, `Credit mode` in `CreditEditor`, or `Pricing input mode` in `CustomerCustomPriceDialog`) at the top of the form using explicit `aria-pressed` `<Button variant="outline">` choices before any mode-dependent fields — never below dependent inputs or under a bottom divider. Keep separate state variables and distinct form inputs for distinct semantic entities (`organizationName` vs. `personName`), preserve user-entered personal and organization details across mode switches without clearing or aliasing them, and pass `personName` (defaulting to the email prefix, never `organizationName`) when creating an organization owner or member identity.

### Pricing and commercial inspection

Rounded financial amounts and changes must expose their exact values to touch and keyboard users. Use a focusable amount button and a popover when precision is omitted.

Workspace spending labels identify the shared balance and the all-time workspace charge at their amounts. Show one funding action linked to account billing and keep workspace limits separately accessible.

Group grant history with customer inspection actions and place balance-changing actions after a menu separator. Apply this order in the directory and customer detail.

The base text rate starts at zero. Both monetary and credit editors show the inclusive range for each band, accept positive increasing token thresholds, and stop offering additional bands at 32.

Use a right-side sheet for a current price comparison. Show both comparable rates with the currency, unit, route and threshold used by the platform. Distinguish unit spread from realized gross profit and label missing evidence. Place historical revision differences behind the current comparison. Price editors show complete input-token bands and preserve dirty input through accidental dismissal. Workspace model trials present applicable customer rates separately from upstream plan descriptions.

Audit history distinguishes an empty filtered result from an empty journal. Clearing filters resets the category and query together and returns focus to search.

Localize billing request counts as complete phrases so each language controls the order of the count, noun and settlement status.

A tab that groups multiple entity types must not show an unlabeled count for just one type. Keep counts with the entity they describe.

## Decision-focused interface copy

Customer access handoff presents a copyable sign-in address for the current installation. Keep first-request instructions in the linked guide.

Registration policy and the registration review queue link directly to each other within their owning Settings and Customers tabs. Display the pending count on the review action when positive.

Empty-state descriptions may identify a prerequisite. Omit instructions that simply restate the adjacent action labels.

Use field labels, units, comparable values and action names to make workflows clear. Remove introductions that repeat a title, describe visible controls or explain unrelated product behavior. Keep concrete errors, prerequisites and irreversible consequences at the affected action.

New text price and credit tariff menus use the registered route’s text eligibility. Missing media price specifications alone never establish eligibility. Inspect route pool candidates and upstream modality metadata even when a public alias hides the underlying model name.

A catalog model can be labeled free only when the complete applicable tariff establishes zero charges, including all token categories, context tiers, the request fee and the minimum charge. Show positive per-request charges alongside token rates.

Unresolved financial report entries link their public request reference to the owning workspace log when that workspace is accessible. Older responses without scope remain readable.

Keep the financial reporting cutoff fixed while inspecting report tabs and model details. Refreshing the report advances the cutoff. Opening unresolved items must preserve the reporting interval and focus the destination heading.

Standard price directories show the comparable unit spread and billing unit alongside selling rates. Identify partial quote coverage, reserve publication timestamps for price details, and keep realized profit in financial reports.

On pricing tabs, identify the mode used for billing independently of the selected tab. Browsing an inactive schedule must not imply that a publication or preparation job is running.

When an explicit pricing tab is open, keep both tab destinations available across navigation and reload, including before a credit unit is configured.

A full-page empty state fills the available route height whether mounted directly in the route body or inside a list wrapper.

Workspace activity summaries keep the workspace, request count and charge visible at every viewport width. Long workspace names and charge amounts wrap within their cells.

Present default and custom key setup together in the confirmation dialog. A composer that opens this dialog needs only one setup action.

On workspace Overview, expose a prerequisite action once. Keep the primary action visibly labeled on phones and use status counts to inspect the underlying resources.

Direct video-mode links open the Video composer and its existing availability or setup state. A saved session retains its own workflow.

Organization and workspace creation derive the address from the name. Preview the organization settings or workspace destination and expose identifier constraints when editing the address.

Upstream incident notices and their polling belong on the administration overview and supply management routes. Keep customer, registration, pricing and other unrelated tasks free of this alert.

Registration queue links retain the selected review status on reopen and browser Back. Preserve unrelated query parameters when switching status.

Tiered price forms focus the first invalid token threshold on submit and recompute the next threshold when its preceding boundary changes. Range previews show an em dash for an unsupported endpoint or a lower bound that repeats or precedes the previous tier.

Tariff editors submit the revision observed when opened. On a revision conflict, preserve the draft, prevent stale resubmission and refresh the current tariffs for inspection.

Purchase comparisons identify the selling rate as standard or promotional in both desktop headers and mobile field labels.

Price editors show the billing unit and quantity basis in titles or field labels. Surface decimal precision limits when an amount needs correction.

Pricing editors show a single decision footer. When confirming draft dismissal, focus Keep editing, offer Discard changes, and prevent publication until editing resumes.

When a pending model lookup can replace a pricing form with prerequisite actions, keep the draft controls disabled and cancellation available until the lookup settles.

Registration validation focuses the first invalid field and associates the inline error with that control. Editing an unrelated field preserves the error.

When a price comparison already identifies the model, label its quotes by provider and include the upstream route only when it differs from the displayed model or the provider name is missing.

Promotion lists keep dates, scope, and actions visible when a quote is expanded. Give the comparison the full row width inside the dialog at desktop, tablet, and phone sizes. Promotion terms show changed rates and media billing terms first, with the original and resulting schedules available on demand. Expand terms in the selected promotion row and associate the toggle with its details.

Workspace spending-limit feedback uses the parsed amount. Show the consequences of a valid limit only. On invalid submission, focus the amount field, associate its inline error, and clear the error when the amount becomes valid.

When a mobile sheet opens a separate dialog, hand off focus after the sheet closes. Immediate dismissal of the dialog must return focus to its original action in the reopened sheet.

Routing forms open on the rule name. Keep priority and weight ranges with their advanced fields and preserve their values across disclosure changes.

Provider analytics shows one empty state when all reported usage, balance and payment lists are empty. Preserve available figures when only some lists are empty.

Provider model directories size rows to their available container. Keep model identity, status and row actions visible together, including inside the model browser. Secondary actions belong in the row menu.

Promotion lists keep dates, scope, and actions visible when a quote is expanded. Give the comparison the full row width inside the dialog at desktop, tablet, and phone sizes.

Show the customer charge state once per request-detail field. Reserve secondary text for distinct information such as a refund or unresolved settlement.

Filtered operation directories must scope the active detail and request runner to a visible result. A zero-result filter removes the runner. Clearing the filter restores the prior explicit selection when available.

Admin report request inspection stays inside the active report sheet. Preserve report filters, the loaded list and keyboard focus when inspecting matched or unresolved requests.

Model economics distinguishes incomplete records from operator tasks. Keep net revenue, recorded supplier payables and net contribution together, and place request evidence inside the report.

Provider preset connection actions require a loaded configured-Provider directory so existing integrations cannot briefly appear as new choices.

Catalog controls, results and counts must follow the current URL on same-route navigation and browser history traversal. Model detail return links preserve catalog search, filters and sort in their destination URL. Opening the bare directory restores its defaults. API Explorer search and group filters also travel in its URL so reload, sign-in and return from an operation reference restore the visible request. Customer directory search and type filters must survive opening a customer, inspecting detail tabs and returning through browser history or the parent breadcrumb.

Request log search must survive a reload. Opening a request from a log creates one browser history entry; inspecting its neighbors replaces that detail entry. Back and dismissal return to the same filtered log. Direct and unavailable detail links provide in-place recovery even without a prior list entry. A row's model button and the row itself are distinct keyboard openers: activate the detail once and return focus to the control actually used. Request status text, including the HTTP status, and the full timestamp under the model name must wrap within their cells on narrow screens.

Workspace base rates with only model, input and output columns must fit a 320px phone. Keep the accessible pricing explanation outside the scrolling table so it remains readable even for wide multi-category tariffs.

Standalone authentication, setup, invitation, and agent-authorization pages (`/login`, `/register`, `/reset-password`, `/setup`, `/invite/:token`, `/connect`) must share the `.dashboard-login` shell (`.dashboard-login-topbar` with uniform ghost controls and `.dashboard-login-stage`) and present one unified centered panel rather than asymmetric multi-column card grids, redundant summary cards, dangling outside-panel disclosure buttons, or duplicate blocker alerts. Shared `<Checkbox>` controls keep checked-and-disabled states clearly legible (`disabled:data-[state=checked]:opacity-75`).

## 8. Standing Visual, CSS, Navigation & Error Invariants

- **Unmistakable `aria-pressed="true"` choice/toggle buttons**: Never distinguish selected vs. unselected choice/preset buttons solely by swapping `variant="secondary"` against `variant="outline"` (whose backgrounds collapse in dark mode). Express choice/toggle selection with `aria-pressed={selected}` on shared `<Button>` controls backed by `--choice-active-bg` / `--choice-active-fg` / `--choice-active-border` in `apps/dashboard/app/styles/foundation.css` and `apps/dashboard/app/components/ui/button.tsx`.
- **Zero cell text bleed on fixed-layout tables & Tailwind-safe table layering**: Baseline bare `table`/`th`/`td` rules MUST live inside `@layer base` in `apps/dashboard/app/styles/foundation.css` (never unlayered) so Tailwind utility overrides on shadcn `<TableHead>` / `<TableCell>` apply cleanly without `!important`. Fixed-layout tables (`table.table-fixed`, `.billing-transactions`, `.billing-invoices`, `.gateway-request-table`, `.activity-charge-breakdown table`, `.operator-session-table table`) must size timestamp/date/status columns to fit full localized date+time strings and enforce `overflow: hidden; text-overflow: ellipsis;` via the global safeguard in `foundation.css`.
- **No gapless flex-column detail surfaces, CJK-unsafe `leading-none` titles, or negative top margins**: Under Tailwind v4 Preflight (`p, h1..h6, dl { margin: 0 }`), every vertical content container (`flex-direction: column`) such as `.model-route-detail` MUST declare an explicit `gap` so prose paragraphs never touch adjacent buttons/controls. Shared title primitives (`CardTitle`, `DialogTitle`, `Label`) MUST use CJK-safe `leading-snug` (never `leading-none`), and global stylesheets must never apply negative top margins (`margin-top < 0`) to banners or section intros.
- **Zero raw database, storage, or transport errors in product UI**: Never render raw SQL/PostgreSQL/ORM strings (`SQLSTATE`, `PgDatabaseError`, `duplicate key value violates unique constraint`), internal storage jargon (`Durable storage is unavailable`), raw HTML proxy pages (`<!DOCTYPE html>`), or raw browser fetch strings (`Failed to fetch`, `Load failed`), and never inject unlocalized English `error.message` strings into Chinese alerts. Classify errors in `apps/gateway/src/error.rs` and sanitize/localize them through `apps/dashboard/app/lib/user-facing-error.ts`.
- **Single sidebar navigation & search placement**: Use one left sidebar (brand mark + workspace switcher in header; primary destinations in main list; Docs, Admin when authorized, and account menu in footer; Admin Settings last). Use tabs for second-level navigation rather than promoting secondary features to top-level sidebar items. Keep search as a compact shadcn `Popover` icon outside Models (which uses a directly visible toolbar filter) and Logs (which retains a directly visible search field).
- **Reference-led UI design & UX review gate**: Borrow proven patterns from mature products (OpenRouter for model/gateway surfaces, Manus for calm agent-product surfaces) while preserving Niu's brand tokens and shared shell. Inspect rendered desktop (light/dark), intermediate/split-pane, and mobile (`390×844`) views including open menus/dialogs and keyboard focus; do not declare completion from closed-state screenshots or unit tests alone.
- **Password & session ergonomics**: Enforce an ordinary 8-character password minimum (`MIN_PASSWORD_CHARACTERS = 8`, max `1024` UTF-8 bytes, preserving spaces and Unicode) consistently across UI hints, SDKs, OpenAPI, and backend handlers. Background `/api/v1/session` restoration retries transient `502`/`503`/`504`/`408`/network blips before giving up so brief gateway restarts never eject signed-in users to `/login`. On `/login`, never leave the submit button stuck on `"Loading…"` while `/api/v1/auth/config` is settling.
- **Developer-ergonomic defaults & public catalog**: New workspace API keys default to **Never** expiring (`ttl_seconds: null`, with explicit 7d/30d/90d/1y choices) and present tabbed copy-paste quickstart snippets (`cURL`, `OpenAI JS`, `OpenAI Python`, `Anthropic`, `Gemini`, `Claude Code`, `Codex`, `Cursor`) scoped inside `<PageHeaderTabsTargetContext.Provider value="">`. Public `/models` and `/models/:id` remain directly browsable by unauthenticated visitors via `GET /catalog/v1/models` without redirecting to `/login`. Playground streams `reasoning`/`reasoning_content` inside a collapsible Thinking panel, requests `stream_options: { include_usage: true }`, defaults both `temperature` and `maxTokens` (`null`) to **Model default** (`模型默认`, omitting `temperature` and `max_completion_tokens` unless explicitly set by the user — never hardcoding `4096` caps that truncate reasoning/code responses), and renders completed HTML/CSS/JS or SVG responses in a toggleable **Preview / Response** (`预览` / `原文`) sandboxed `<iframe sandbox="allow-scripts">` (strictly without `allow-same-origin`, with `referrerPolicy="no-referrer"` and a `default-src 'none'` CSP) alongside Reload, Download, and single-level Dialog Expand controls, mirrored in the Context panel's Deliverables tab.
- **Chinese UI localization of Provider (`供应商`) & non-connector Provider iconography (`IconServer2`)**: All Chinese UI copy (both `apps/dashboard/app/shell/locale-messages.ts` values and inline Chinese strings in `.ts`/`.tsx` files) must localize upstream model `Provider` / `Providers` cleanly as **`供应商`** (e.g., `添加供应商`, `已配置的供应商`, `供应商 API 密钥`), never leaving untranslated English `"Provider"` mixed into Chinese text. Represent upstream model Providers consistently with infrastructure iconography (`IconServer2`) across sidebar navigation (`admin-navigation.ts`, `navigation.ts`), default fallback marks (`ProviderMark.tsx`), and empty states — never with electrical plug/connector icons (`IconPlug`, `IconPlugConnected`). Both invariants are enforced automatically in `apps/dashboard/test/ui/LabelConsistency.test.ts`.
- **Two-tier platform administration & root admin-first landing**: Root administrators (`permissions.root_admin`) exclusively manage platform administrator delegation under `Admin → Settings → Administrators` (`管理员`) with `aria-pressed` role toggles (`Platform administrator` / `Root administrator`), current-password confirmation for password accounts, and strict protection against removing the last active root administrator. Root administrators default to landing on `/admin` after sign-in when no explicit `returnTo` is supplied, and keep the sidebar **`Switch to workspace` (`切换工作空间`)** control to test provider/model/key setups anytime.

Never nest `<form>`, `<Input>`, or `<Textarea>` controls inside an `<Alert>` banner; keep alerts strictly for status/error messaging and compact recovery buttons, placing forms on the surrounding neutral surface.

### Provider setup and shared models

- For an unconnected preset, Settings opens a single shadcn Dialog with the Provider name, API key input, Confirm and Cancel. No key name, endpoint, format, inference toggle, model selection, scope, discount, pricing condition or import action. Replace shows the masked current key and asks only for the new secret. A custom integration can request genuinely unknown connection details separately. Resolve official brand identities consistently with `resolveBuiltinBrandSlug`.
- Once connected, Settings opens Provider detail. Show one or two keys without expansion on both surfaces. For larger groups retain the selected key and a serving key alongside the full count. Keep the first ready model in view. Show stable masked key numbers, last successful use and status. Securely deduplicate complete credentials within authorized scope. Preserve the previous working key until its replacement succeeds. Reconcile lost responses on the server. Report discovery and verification separately and preserve each already usable model. See [Provider onboarding](../product/provider-onboarding.md).
- Keep one public identity per equivalent model. Bind each actual attempt to its real account, key revision and applicable purchase terms. Never require a route suffix to select a model.
- Show the full applicable schedule with its source, currency, unit, effective period and conditions. Distinguish list rates, estimates, billed costs, payments and customer charges. For a pending amount, show the missing evidence and known subtotal. Never substitute a zero or a weighted average.
- In reconciliation summaries, count unique customer requests. List attempts separately in the details and explain overlapping checks. A matched charge and payable can still lack funding attribution. Keep pending amounts out of confirmed margin. Apply these rules to screen, export and print views.
- Across **every** Provider (built-in and custom — never special-casing a single brand), the **`Edit key`** (`编辑密钥`) dialog opens a compact single-column modal (`sm:max-w-md`) exposing strictly **API key name** and **Replace provider API key (optional)** — never a disabled `API format` selector, `API base URL` endpoint input, or duplicate `Enabled for inference` checkbox. Endpoint URL edits live in a dedicated **`Edit endpoint`** (`修改接口地址`) dialog accessible from the row's overflow menu (and on unconfigured-key rows) with an explicit offer-invalidation warning. Scoped **`Add API key`** collapses inherited/preset `API format` and `API base URL` inside an `Endpoint settings` (`接口设置`) `<details>` disclosure by default while keeping required blank endpoint inputs directly visible for unconfigured custom Providers. Normalize all derived official brand slugs (`google-ai-studio`, `typesafe-ai`, `qwen-qianwen-ai`, `qwen-qwencloud`, `qwen-alibaba-cloud-model-studio`, `glm-zhipu-ai`, `volcengine-ark`) via the shared `resolveBuiltinBrandSlug` helper across profile logos, integration locking, and preset prefills. Every built-in Provider preset in `builtinBrandIntegrations` MUST ship a dedicated bundled brand mark across `provider-presets.ts`, `provider-logos.ts`, and `lib/providers.ts` (never falling back to a generic server icon), enforced by `GoogleProviderPreset.test.ts`.
- Show credentials and model inventory before policy and integration settings. Distinguish imported, enabled, priced and live verified states. Report partial writes and retain retry actions.
- Use the public model identity for discovery and standard pricing. Keep concrete route keys for dispatch and accounting. A second Provider must preserve the existing selling price. Check cost before enabling supply.
- Keep management actions reachable on narrow screens even when section tabs move into the page header. Check desktop light and dark themes and 390 × 844 in a browser.
- Dialog grids use a zero-minimum column. Scroll wide data tables within the table region so the title, fields and confirmation stay in view. File inputs triggered by a visible button must not contribute invisible scroll width.

### Administration architecture, procurement terms, and exact accounting invariants

- **Unified 10-item, 3-group admin sidebar & unified credit flow**: Present administration in three semantic groups (`Overview / Providers / Models / Pricing / Customers`, `Finance / Requests / Incidents / Audit`, and `Settings`) with no `"Internal use"` vs. `"Resale"` mode partition. Self-use/internal postpaid accounts use `unlimited_credit = true`; external customers default to prepaid (`unlimited_credit = false`, `credit_limit_nanos = 0`).
- Provider profile **Rename** updates only display name; per-key **Add API key**, **Rename**, **Pause**, and **Resume key** open single-level confirmation dialogs; **Edit procurement terms** (`修改采购约定`) is scoped to a procurement account or credential revision, requires deterministic expression parsing (`POST /api/v1/admin/providers/agreements/parse`) and explicit confirmation before persisting, saves ambiguous expressions strictly as draft (`needs_clarification`), blocks cancellation expressions from creating discounts, handles `409 Conflict` by preserving user input while displaying the latest active revision, supports explicit cancellation while retaining history/cancelled visibility, and never alters customer selling prices. Procurement effective boundaries MUST convert local dates/times strictly in the selected valid IANA business timezone (never hardcoding UTC midnight or silently correcting invalid dates, times, DST gaps, or timezones), display and edit-readback identically with exclusive end boundaries (`[from, until)`), preserve existing non-midnight precision, inherit existing agreement scope and timezone as defaults, and never display raw `account_scope_key` strings or internal UUIDs.
- **No accidental Enter-key publication on pricing or agreements**: Standard price, procurement agreement, and credit-limit editors MUST prevent Enter inside text inputs from submitting or publishing a new revision; publication requires explicit activation of the primary confirm button after reviewing the diff and scope.
- **Exact `i64` decimal-string monetary fields & human-readable breakdowns**: Pass and parse nanounit monetary values as exact decimal integer strings (`BigInt`, validated within `0..=i64::MAX`) rather than lossy JavaScript `number` conversions. Render itemized payable breakdown dimensions as localized human-readable labels (never `[object Object]`, raw internal codes, or UUIDs) and keep unconfirmed/uncertain payables visibly pending reconciliation rather than coercing them to `$0`.
- **Verified external refund vs. pending freeze separation & print/mobile hygiene**: Financial summaries, reports, and CSV/print exports MUST separate `pending_external_refund_freezes_nanos` (frozen balance awaiting verified payment-channel proof) from confirmed external cash refunds and simulated receipts. Apply light surface tokens inside `@media print` so dark-mode printing produces legible dark-on-light tables, and apply `flex-wrap` to report/detail action toolbars so narrow (`390×844`) layouts never clip buttons or overflow horizontally.
- **Independent workspace suspension & atomic invite onboarding**: Customer detail (`/admin/customers/:id`) supports direct member invitations (self-set password links, never administrator-chosen plaintext password handoffs), member revocation, and independent workspace suspension (`PUT /api/v1/workspaces/{workspace}/status`) that blocks new inference dispatch on the suspended workspace without disrupting sibling workspaces, in-flight settlements, or financial ledgers.
- **Single-source Overview monitoring & invalid-link recovery**: Render at most one unified incident/monitoring banner on `/admin` with automatic background retry on transient failures and automatic recovery on network reconnect or window focus (never asking operators to manually reload). Invalid or deleted entity links (`/admin/providers/:missing`, `/admin/customers/:missing`, deleted workspaces) must immediately show a clear recovery state instead of an infinite loading skeleton or silently switching billing ownership.
- **Single-surface product chrome across Workspace, Admin, and Public views**: Both Workspace and Platform Admin render inside the same warm-stone (`--background`) outer frame and `218px` navigation rail (`--card` active pill with `--primary-ink` and `--shadow-subtle`, Niu brand mark, never `IconShieldLock`) framing one elevated `20px`-rounded `--card` work sheet (`margin: 10px 10px 10px 0`, collapsing edge-to-edge at `<= 767px`). Public catalog and pricing pages (`.public-models-main`) and standalone auth/delegation screens (`.dashboard-login-card`, `/connect`) inherit the same warm-stone outer frame and elevated `--card` sheet without decorative background gradients or stacked white-on-white cards. All Workspace, Admin, and public catalog content surfaces (`.gateway-route-content`, `.public-models-main > *`) MUST adapt fluidly to the full content area width (`width: 100%; max-width: none;`, aligned flush with `.dashboard-page-header` and `#dashboard-page-tabs` via `--page-gutter`) — never clamp management pages, lists, or tables to a fixed `max-width` such as `1120px` (reserve reading-width caps strictly for chat/video threads, prose paragraphs, dialogs, and standalone auth cards). Full-height interactive workbenches (`/generations`) fill the rounded sheet edge-to-edge without page gutter padding; management sections separate via crisp hairlines (`divide-y` / `border-border/70`) and quiet `bg-muted/45` tonal metric blocks rather than `bg-card` slabs. Every rounded scroll surface (`.app-shell .main-panel`, `.public-models-main`, `[data-slot="dialog-content"]`, `.playground-transcript`, sidebar content) MUST clip cleanly to its corner radius (`overflow-clip-margin: 0`) and style its scrollbar with a transparent track inset past the corner radius (`margin-block: 20px` on `20px` sheets, `margin-block: var(--radius-dialog)` on dialogs, `background: transparent`, pill thumb with `background-clip: padding-box`, and Firefox-scoped `@supports (-moz-appearance: none)` thin transparent scrollbars) so scrollbars never square off or bleed into the rounded silhouette.
- **Complete `/v1/credits` ledger transparency across Workspace, Settings, and Admin**: Every customer-facing and admin balance view (`WorkspaceCreditsPanel`, workspace Overview, Settings Credits, and Admin Customer directory/detail) MUST resolve the primary account by `platformCurrency` (never blindly `accounts[0]`), label the owning billing organization and active platform billing currency, always expose `Balance`, `Approved credit`, `Reserved for requests`, and `Available to spend` (never silently omitting `$0.00` credit limits or active request holds), surface an unmistakable currency-mismatch warning plus an `All currency accounts` table whenever balances exist outside `platformCurrency`, and keep Admin funding/credit actions enabled to initialize a missing `platformCurrency` ledger row.
- **Responsive narrow 6-tab grids (`390×844`)**: Six-tab top-level bars (such as Platform Settings) automatically lay out as an even 2-row × 3-column grid at narrow mobile widths (`<= 480px`) with `height: auto` and `overflow: visible` so no final tab clips half a character off-screen.
- **Human-readable product copy & unified local time**: Never expose database/engineering jargon (`单事务`, `原子创建`, `原子切换`, `atomically`) in user-facing UI strings. Format operational timestamps (grants, audit logs, administrators, customer billing ledger, registration review) consistently in the user's local timezone by default instead of mixing hardcoded UTC and local timestamps on adjacent views.
- **Strict authorization boundaries on workspace settings & delegation**: Platform Administrators set workspace spending limits via dedicated platform-admin endpoints (`/api/v1/admin/workspaces/{id}/limits`) without impersonating workspace membership. Agent delegation requires authorized membership in the exact target workspace; non-member admins hand off a pinned `/connect?workspace=<slug>` link to the workspace owner, and `/connect` refuses to fall back to another billing workspace when an explicit `?workspace=` hint is unauthorized.

## Provider connection and cost confirmation

For a preset, the API key is the only required visible input. State the verification spending limit and what will be published before submission. Keep endpoint overrides, discovery-only mode and key labels under advanced settings. Show the connected models immediately with their availability, purchase cost, standard selling price and separate OpenRouter reference. Never imply a platform-wide incident is specific to the newly connected key.

Preserve the verified public or active agreed price separately from net cost across rechecks and key pause and resume. Reapplying a percentage to that same reference must be idempotent. When only net cost is available, disclose compounding and never label it as list price.

Match the exact model, endpoint region, unit, currency and context band. For direct endpoints use the verified provider schedule. A lower marketplace reference cannot authorize a direct route. Preserve existing selling prices. When no trustworthy cost exists, request only the missing model's rates. Show cache read, cache write, reasoning and context bands when applicable. Show the discount basis and resulting rates before confirmation. Repeated discounts use the original comparable public or agreed schedule. Recheck the selling price and promotions on the server before applying a cost increase.

See [Provider price references](../reference/provider-price-references.md) for the comparison and its scope.

The provider's model list includes configured commercial routes that predate automated discovery. Match a route by both credential and model alias. Keep existing offers editable, exclude personal routes, and distinguish connected routes from verified callable models. A missing discovery record alone cannot establish either an empty inventory or a successful live check.

Operators must be able to add and edit models directly from Models and costs on an existing provider. Discover upstream IDs with the selected saved key and exclude only models already mapped on that key. Clear selections when changing keys. Import and verify only the explicit selection and disclose probe and publication limits before submission. A route or visibility toggle must preserve the original capability data and purchase qualification. Show separate actions for an inactive offer and a disabled route.

### First-use model management

- The default administrator Models view accepts a model name without requiring a provider choice. Keep custom routing available separately. Reuse the provider's model and cost actions, retaining the selected key and upstream identifier. A configured route, a published price and a verified callable route are distinct states. Use current credential readiness for the verified label. Show incomplete reads separately from an empty catalog.
- Only explicit selection changes batch scope. Search, visibility, a reference-price match and rate edits must never select more models. Preserve selection across filtering, expose the exact names before committing, and keep unpriced, invalid and zero-priced rates distinct. Missing required prices block the selected batch. Show additional meters, currency, effective purchase cost and whether a selling price will change. Never silently replace a pre-existing customer price during supply onboarding.
- Show the affected model and consequences before stopping a route. A catalog visibility change is independent of workspace authorization. Carry the public model identity into the workspace and name the payer and grant scope before creating a trial credential. Model-specific quick trials request a one-hour key limited to the requested models. If access is missing, preserve the requested model and offer a recovery action.
- Evaluate discovery, scope comprehension, successful use and recovery separately. Verify the result against a real response and its receipt. Record whether an unfamiliar operator needed help separately from technical execution.

### Preserve model selection across provider screens

A model-specific Add action carries its exact upstream ID and key into review. Similar names must never substitute for it. Changing the key clears that choice. The initial pricing count and the default review list use the same eligibility rule, including inactive models that already have prices only when the operator broadens the filter. A connected route alone must never be presented as a verified model.

A directory choice opens a single confirmation with one model identity, verification budget and publication choice. Do not repeat the search form unless the operator asks to change the selection. Keep verification results scoped to the affected key and models with an explicit way back to all models. For batch pricing, start with model choices and show missing base rates on selection. Keep optional meters editable on demand and show populated ones during review. A slow credential must not hide other sources that have already loaded.
Source verification belongs to the credential and upstream ID. List callable public models independently using the current public catalog and route trial actions through the selected workspace.
A model awaiting a first quote belongs to pending work unless explicitly disabled. When platform currency is missing, price editors must explain the dependency, link to currency setup, and support retry without guessing a currency.

For Provider verification, suggest the known endpoint currency before consent, prefer an explicit quote or administrator choice, and disclose when automatic selling price publication cannot cross currencies. Never convert a limit or reuse a previous authorization.

When moving from a key to its model list during discovery, resume the current server job and reload prices when it stops. Never treat a pending import as a disabled model or require manual refresh to reach cost entry.

For Provider onboarding, show discovery, verification and callable availability separately. A saved cost does not imply publication. Configured models with no quote must offer cost entry. Keep the upstream selection, currency and total verification budget visible before dispatch. Check the specific job until it finishes, then refresh the inventory. An idle list must not repeatedly load every key, offer and model. Use the percentage paid throughout purchasing. A value of 90 means 90% of the stated basis for every applicable tier and meter. Send exact structured prices directly. A key replacement must distinguish missing models from incomplete verification and identify any private prices that would be deactivated before accepting approval.

Provider detail has four sections. Keep Models and costs, API keys and health, Usage and settlements, and Settings reachable by stable links. Pending key replacements must survive reload and list affected offers before switching. A usage filter scopes the exported usage. Outstanding balances span all periods. Show the entered payment and resulting outstanding amount together before submitting a partial payment.

Verification consent covers one run in one currency. Show the total cap and currency alongside the action, reset any increased limit when leaving the task, and use the known procurement currency for a single-model retry. A currency mismatch must lead to a corrected verification decision without forcing the operator to edit the model's prices. Never silently exchange currencies or increase the limit.

A missing cost can be verified and published at cost in one explicitly authorized check. Show the verification cap, keep verification without publication available and preserve existing selling prices and customer access.

Keep the connection result open through discovery, verification, and publication. Provide a direct link to the models discovered by that key. Count each mapped model route once even when multiple keys discover it. Only the owner of a shared offer can edit it. Discovery by another key does not confirm a separate purchase price. Keep disconnected providers searchable with their billing history intact.

A key action opens its filtered procurement agreement list. Editing starts from the specific agreement row. A new agreement must not inherit an unrelated key, account or model scope. Keep rename and verified replacement separate and do not expose a duplicate combined key editor.

For routes created before per-key verification records, show a model as callable only when its enabled, healthy route is available and its exact public ID is callable in the live catalog. Never infer new per-key verification from the public listing. A per-key record takes precedence. Preview OpenRouter advertised base and conditional token rates separately from the total verification budget. Unknown rates stay unknown.

Provider usage summaries and their CSV exports show one text row per model and currency across offer revisions. Sum the recorded amounts at integer precision. Keep revision details available in the ledger and never reprice historical usage at current rates.

Usage and settlement reads must be independent of route qualification and offer inventory. Keep their caches separate by provider and period. A transient summary read may retry once while the same view remains active. Never retry payment submission automatically.

Provider counts, offer pages and key inventories must agree on configured, isolated and healthy routes. Evaluate serving keys once per scoped inventory read, after applying any page cursor. A failed read must never clear an upstream refusal.

An imported model with no readiness record or offer on an active commercial key needs a pricing action even when its route starts disabled. Preserve paused offers, disabled keys, owner-funded mappings and health isolation.

For imported models, price lookup alone carries no spending authority. Show the source currency, settlement currency, full tier schedule and per-meter settlement amounts before verification. Cross-currency settlement requires a positive operator-supplied fixed rate and fresh confirmation after each change. Never silently reinterpret amounts on a currency switch.

### Provider model recovery

Before paid protocol verification, explain that saving new capabilities preserves prices and pauses traffic on that route until access is verified again. Require a clean editor. Use the saved model revision and capabilities from the receipt for the next edit. Identify the exact model and key before requesting a separate, bounded access check. Review, refresh, dismissal and cancellation are read-only. Never authorize an access check as a side effect of saving protocols. Show the final cost at full precision or indicate that settlement is pending.

Keep the model and key in context when reviewing upstream access. Show the provider response category, the next action, and any mandatory wait before requesting consent. Opening or refreshing a status view is read-only. A model action must send exactly one alias and the displayed credential revision. Only a separate key action can request multiple models. Report the submitted run's currency even after the next limit changes. Use one page-level primary action, with secondary controls for repeated rows. Unknown meters must never inherit a known meter label.

Keep one-time verification and automatic rate-limit recovery separate. Show the affected key, shared limit, currency, duration, non-renewal and reservation basis before authorization. Show remaining authorization and expiry next to revocation. Refreshing or dismissing the panel cannot authorize spending.

### Provider cost review

The picker and the existing model's price lookup share one schedule view. Keep the channel currency, source and each context boundary visible alongside the separately labelled OpenRouter comparison. A change of currency requires a zero-cap import before verification. Show positive differences per comparable meter after conversion, including longer contexts. Preserve edited rates across discount toggles and invalidate confirmation on price changes.

### Connecting a provider and adding a key

Show the destination before accepting a key. Bind quick add to the displayed preset or a single unambiguous endpoint and protocol. An explicit custom endpoint starts blank. Never fall back to a different service because the provider has no keys. The default action, including Enter, must match the disclosed verification and publication terms. Missing or incompatible settlement currency defaults to free discovery. Highlight actionable quotes before missing quotes. Keep the selected key in filters, counts and searches until the operator explicitly leaves that scope.

When multiple keys discover the same alias, a grouped overview may show one route owner. Opening another key must select its own readiness, agreement revision, cost and verification target. A sibling discovery alone never authorizes editing the owner's offer or implies verified access.

Pool size describes endpoint membership. Never report it as the number of healthy alternatives. Use live, model-specific eligibility for pause impact. An inactive shared model links to the owning key, and a sibling cost confirmation must not publish or replace the shared price.

A nonzero or unresolved per-request fee must be visible in the model picker even if both token rates are zero. Keep the entire selection in free review and exclude such prices from token-only retail defaults, including conditional fees.

Model discovery and subsequent cost review must display the same request or song fee. A stored non-token quote cannot lead to a token-only cost form. Show applicable cache write and reasoning prices alongside cache reads and disclose upward rounding of fractional nanounits.

Display unpriced dimensions in the model picker, cost review and individual verification dialog. A warning about additional fees must route selection to free review without preauthorizing a paid call or publication.

A fixed charge per completed text request is a separate currency amount. Show it independently of per-million token prices in cost review, selling price, activation and payable details. Never infer a free request from zero token prices. When verification would exceed its consented cap, preserve the quote, show the required amount and leave the next limit choice to the operator.

When opening a workspace model trial, respect an explicitly requested key. If a draft restores a key scoped to another model, reuse an authorized key from the current workspace before offering to create a new one.

When a saved model or connection changes during an approved check, identify any skipped request and direct the operator to review the updated configuration. Show the cost of completed checks separately. If capabilities cannot be applied after a paid check, direct the operator to recorded expenses and disable the stale action until the model is reopened. Keep recovery explicit and preserve the original spending limit. Never retry a paid check automatically after an edit. The isolated-model action retains the saved model revision from the row the operator opened, including on a pooled credential. If the revision is unavailable, ask for a list refresh before enabling verification.

After a key change, keep a direct path from the key to its paused models even if all probes succeeded. Let administrators correct text costs while a price remains paused. Saving a correction must preserve the pause and customer price. Show the revised rates before explicit activation, and authorize only the revision reviewed.

Provider onboarding defaults to catalog and price discovery across presets, custom endpoints and additional keys. Enter submits the displayed action. Verification requires a visible spending limit and explicit authorization. Publishing a missing price and widening workspace access are separate decisions.

Keep the search and upstream results available after canceling a candidate. Identify batch variants before comparison. Keep selected models visible across filters and distinguish missing quotes from free usage. Compare any discount with both its original basis and current costs, showing increases before saving. On narrow screens associate usage labels and amounts directly with the model.

Catalog errors must offer a retry within the current review, preserving the selected identifiers. When returning to comparison, a failed lookup of the reviewed channel must distinguish the prior model from confirmed candidates. Never restore a stale quote or imply availability from navigation history.

Switching from a discount to individual rates must carry the discounted source amounts across all bands and request fees before currency conversion. Keep manual exceptions distinct and preserve them when recalculating a discount. Clearing exceptions requires an explicit action. Compare compatible costs to the standard selling schedule before submission and identify the affected meters. An unavailable selling price is not evidence of profitability.

First-run Provider review keeps discovery available before platform currency setup. Explain the prerequisite before presenting a disabled rate editor, preserve the chosen model, and re-read the platform currency after a successful setup in another tab. Keep manual refresh available. A free catalog lookup must not promise paid verification. Scope result counts to the current selection and keep a direct route back to the full inventory.

A quote comparison must name the applicable rates and conditions before approval. Show UTC weekdays, time windows, overnight boundaries, input thresholds and one-hour cache write charges when advertised. Never label a numbered condition as a price. Require cost review for time- or duration-dependent prices. Compare only like currencies and populated meters across all tier boundaries. Exclude cache-write ceilings from exact differences. Keep quote review in a single scroll area.

A pending Provider key replacement must remain discoverable from the Provider list and administrator overview even while the original key is serving traffic. Link by Provider slug and visible key label. Load current impact for a unique pending match before offering any decision. Missing or ambiguous targets stay on the key list. Opening, reloading or closing a review never grants consent, submits a new secret or cancels pending work.

Provider model editing distinguishes a display name from the exact upstream model, API model ID, permission to dispatch through a particular key, and visibility to visitors. Show both names in search results. Require a fresh decision for each change of upstream target. Renaming alone preserves the current price, authorization and availability. Keep the chosen name across catalog refreshes while updating other metadata. Clearing it restores the upstream name on the next sync. Flag possible price pauses before saving a change to the upstream target or capabilities. Reopen a paused offer for review only after reloading its identity, matching the source and model, and verifying the upstream target was retained. Never reactivate a price by opening a review.

Show a reason next to each Provider candidate that requires cost review, including batch-only prices and missing meters. Count the full selection separately from models with usable prices. A mixed import defaults to free review. Removing an exception must preserve that decision until the operator explicitly changes it. Filtering a submitted batch or processing one member keeps the other members in scope, including after a same-tab reload. Restore only the display filter and read current status from the server. Never restore authorization to spend or publish.

Model search accepts display names, readable fragments and exact IDs. In a provider comparison, retain matching configured sources alongside new candidates, and show the actual model identifiers. Distinguish batch variants, current purchase costs, paused prices, standard selling prices and advertised rates. A disabled mapping without an initial offer is not evidence of an operator pause. Share the first-price and offer lookup rules across the directory and provider details. Open the matching key and model from a comparison.

When one upstream catalog fails during comparison, keep the query, the last reviewed identifier and unaffected results. Offer one source-specific retry, never a second retry for the same interrupted review. Show repeated failure without restoring an old quote or granting new authority.

When a Provider edits a synchronized catalog name, show that an upstream refresh can overwrite it and keep the stable API model ID visible. Do not advertise a permanent alias unless it is stored independently of catalog refreshes.

### Provider discovery and first model selection

Default new credentials to free discovery across presets, custom connections and additional keys. Make profile-only creation explicit. Distinguish catalog visibility, credential authentication and successful model verification. Disclose the scope and spending limit of automatic verification before consent. Clear that choice when the credential or destination changes. Carry the selected connection and exact model alias through pricing, including counts and available actions. Let administrators deliberately return to all models on that key or across the provider.

For an imported model, a completed catalog lookup must lead directly to review of applicable rates or entry of missing costs. Keep reference-only rates visible without using them to fill purchase prices. Distinguish a failed request from incomplete pricing and an ambiguous model match. Never instruct an administrator to import the same model again.

Before replacing a Provider key, show current model coverage and backup availability for the selected key revision. Identify the interruption risk again when rates would pause. After switching, separate prices paused by that replacement from unrelated discoveries and earlier pauses. A review link may open the matching paused offer, never authorize it. Recheck the credential, alias, offer and saved revision before resuming a corrected price.

For a healthy legacy route, resolve its exact callable catalog ID consistently in Provider search, model status and workspace trial links. Prefer the configured public ID when listed, then the exact published channel alias. Do not infer availability from display names, upstream names or similar versions.

Model editing must preserve the selected key and model through save and review. Show the exact published ID when available. Let administrators return to the original upstream model without replacing its draft name or metadata. Disable unchanged saves in the form and in its submit handler.

### Simple dialogs, structured inputs, and loading polish

- Keep primary onboarding and creation dialogs minimal: preset connection asks only for the API key with a visible `Get key` link beside the label (custom connection asks for URL, protocol, API key, and optional name). Optional auto-verification, probe caps, aliases, and profile-only modes live inside a single collapsed `Advanced options` disclosure while preserving free `discover_only` defaults and explicit consent on paid calls.
- Prefer structured inputs over natural-language round-trips: procurement agreements default to direct `Discount %` and `Per-1M rates` inputs that construct deterministic backend terms directly; contract-wording parsing (`Parse wording`) is an optional secondary mode for complex multi-clause terms.
- Never nest boxed cards inside modal dialogs; use calm hairline dividers (`border-t border-border/60`) and concise one-line status descriptions instead of multi-paragraph disclaimers or legalistic checkbox essays.
- Replace legacy `.provider-empty-state` slabs with transparent, card-free `<Empty>` primitives.
- Never render bare `<p role="status">Loading…</p>` text or bare `Loading…` labels anywhere in the dashboard: use `<TableSkeleton>` / `<ListRowsSkeleton>` for collections, `<Skeleton>` for charts, and inline `IconLoader2` spinners for compact controls.
- Keep API key inputs first above optional verification budget disclosures in connect/reconnect dialogs, keep one primary action plus `⋯` menu per Provider key row, hide zero-valued optional per-request fee fields behind a toggle inside cost editors, and omit auto-generated `raw_expression` echoes that repeat the structured agreement summary.
- When an unpriced imported model lookup returns a unique upstream match, close the intermediate lookup dialog and open the cost editor directly with the matched quote or reference prices (while keeping ambiguous or missing matches explicit in the lookup dialog). Combine isolated-error and pending-model status banners beneath each Provider key row into a single compact footer strip, keep directory comparison toggles outlined rather than competing with the active filter pill, and hide zero-count optional status filter pills.
- Omit elements that repeat information already visible on the same screen: hide status badges (`Connected` / `Partially available`) when a Provider row subtitle already states availability counts, hide sole-key labels (`keys.length <= 1` or active `focusKey`) and use `formatRateMoney` for aligned `.00` decimals in `ModelCosts`, hide key search inputs for `<= 3` keys and hoist shared endpoint/pool metadata once above the key list (deduplicating row isolation badges when the footer strip is visible), hide zero-data usage toolbars and disabled CSV export on empty default 90-day analytics (with no dead-end breakdown link), and omit tab-duplicating navigation sections inside `ProviderSettings`.
- Practice progressive disclosure by default (surface exceptions, hide inactive complexity): tuck optional cost meters, unconfigured per-request fees, and extra context-tier controls under one collapsed `Advanced billing` disclosure in `EditCost` (keeping populated values directly visible); show OpenRouter marketplace references on main model rows only when a model is unpriced or purchase cost exceeds the reference (always keeping full provenance in the info popover); hide cooldown failure-code diagnostics when there is no active cooldown and zero qualifying failures; collapse disabled 429 auto-recovery settings under a disclosure until enabled; and suppress preset row subtitles that duplicate the Provider name.
- Enforce financial, concurrency, and consent safety across every Provider dialog: show `409` conflict revisions in all agreement modes (never blind-overwrite), start new agreement discounts empty with explicit `you pay X% (Y% off)` wording, block accidental Enter-key submits on payment/offer/reconciliation forms, never mute `role="alert"` errors inside `.provider-admin-form`, unlock payment inputs on deterministic `4xx` rejections (locking only on ambiguous network/5xx replay), never pre-fill `'0'` on unpriced invoice reconciliation, format payable timestamps in `row.timezone`, validate media discounts/maximums before mutating offers, generate CSPRNG `idempotency_key`s without all-zero UUID fallbacks, keep `publish` unchecked by default (explicit 0%-margin consent), partition model filter counts mutually exclusively with aligned EN/ZH labels, remove dead/unwired budget disclosures, never close `Add API key` on background reloads, keep modal errors visible inside Pause/Remove dialogs, and use official endpoint placeholders only.
- Keep reference-quality simplicity across secondary flows: merge `Target credential` and `Agreement scope` into a single `Applies to` selector with native date inputs and `data-label` table cells in `ProviderProcurementAgreements`; hide Tier-2 video configuration unless a model has a video schema or video output modality; keep `ProviderConnectDialog` trigger and menu labels unified with explicit result counts; show disconnected Providers marked `Needs key` directly instead of hiding them behind a checkbox; keep the key switcher visible when `focusKey` is active in `ModelCosts`; remove duplicate `ExtraMeterNotice` outside the info popover; cap review lists inside `AddChannelModels`; and render one clean list with direct `Try` actions on ready rows in `ModelDirectory` (no duplicate `Callable models` strip).
- **Clickable entity & action rows globally (`shouldIgnoreRowNavigation`, single hover affordance)**: Every management list, card grid, or table row that represents an entity or exposes a primary navigation/edit action (`ProviderList` connected & preset cards, `ModelCosts`, `ModelDirectory`, `ProvidersView` keys, `ProviderProcurementAgreements`, `customer-directory`, `activity/global-page`, `ModelTable`) MUST make the entire card/row clickable (`cursor-pointer` plus whole-surface hover such as `hover:bg-muted/40`, `hover:border-foreground/20 hover:bg-muted/35`, or `TableRow` `hover:bg-muted/45`) using the shared guard in `app/lib/interactive-row.ts`, so users never have to hunt for a small far-right button while nested controls, modifier-clicks, and text selection continue to behave natively. **Never add `group-hover/row:underline`, `hover:underline`, or `:hover { text-decoration: underline }` to a card or row's primary title**: whole-surface hover already communicates clickability, and underlining the title creates a conflicting signal implying it is a separate link. Reserve underlines strictly for inline prose links and secondary nested links whose destination differs from the surrounding card or row.
- **Card grids for single-column directories (no wide blank-void lists)**: Directories whose items carry essentially one identity block plus an action (`ProviderList` connected/available providers, non-compare `ModelDirectory`) MUST render as responsive multi-column grids of shadcn `<Card>` primitives (`grid gap-3.5 sm:grid-cols-2 xl:grid-cols-3 min-[1800px]:grid-cols-4`, matching `<CardGridSkeleton>`) rather than single-column full-width list rows or hand-rolled `rounded-xl border bg-card` slabs. Reserve hairline rows and tables for genuinely multi-column comparative data (`ModelCosts`, `ModelDirectory` compare mode, `ProviderProcurementAgreements`, ledgers, logs).
- **Tailwind v4 `@layer base` & default-safe primitive contrast**: Baseline CSS rules targeting HTML elements or `[data-slot="*"]` primitives MUST live inside `@layer base` (never unlayered overrides that defeat Tailwind `@layer utilities` such as `hidden`, `w-full`, `bg-card`, or `rounded-*`). `<Card>` renders its real surface (`border border-border/80 bg-card shadow-[var(--shadow-subtle)]`); `<Skeleton>` uses surface-agnostic opacity (`bg-foreground/[0.08] dark:bg-foreground/[0.11]`) so shimmer bars remain visible on both light and dark `--card` and `bg-muted/45` containers; `<AlertTitle>` wraps cleanly (never `line-clamp-1`); `<Empty>` never sits inside `border-dashed` wrapper slabs.

### Public Provider price references

- Keep public quotes, estimated purchase amounts, active offers and selling prices distinct. Show the source, billing tier, unit and conditions beside each estimate. Keep these controls on platform administration surfaces.
- Match exact model IDs. Show image output separately from text. Never offer a text-only verification flow for an unpriced Google image model. Estimate resolution costs only from a compatible image token rate and an explicit token count.
- Apply fixed meter amounts before model percentages and Provider percentages. Source refreshes preserve manual choices. Show mismatched overrides and stale prices for review. Only an explicit action may fill a compatible empty cost draft.
- Stale or currency-mismatched fixed-rate overrides MUST block both single-model draft auto-fill (`PriceReference`) and batch cost updates (`BatchCosts`) with an explicit review alert rather than silently falling back to percentage discounts.
- Batch cost previews MUST fail closed unless fresh standard selling prices and active/scheduled promotions are verified, MUST exclude multimodal/media models and quotes with or offers carrying per-request fees, and MUST use the shared `DialogContent` scroll frame and `ListRowsSkeleton` loading placeholder while identifying `model_alias`, paused offers, and cost increases.
- Sequential batch cost updates MUST distinguish **Saved**, **Unconfirmed** (separating rejected writes from server-uncertain outcomes), and **Not run** per selected offer, keep pre-check revision conflicts distinct from partial writes, and offer a safe refresh that reloads latest offers, reference prices, and selling/promotion floors with cleared selection.
- Price-source sync polling MUST recover from transient fetch failures via bounded automatic retries plus an explicit manual check/resume action so the UI never freezes in `Syncing…`, and fixed-amount editors MUST show the source currency without trailing empty separators.
- Use one Provider settings dialog with a DropdownMenu for API or Document and a public HTTPS URL. Warn before a source change clears estimates and overrides. Never reuse fixed amounts across currencies.
- Batch cost reviews start with no selection. Show current and proposed amounts in the same currency and unit, preserve paused offers, and distinguish saved rows from unconfirmed rows if the batch stops.

### Commercial discovery, approval and receipts

- Derive interface filters, badges and examples from the same explicit API
  capabilities. Treat text output as a modality. A callable model, key scope
  and protocol grant must agree before showing an invocation example. Use
  environment variables for credentials in every copied snippet.
  The Codex CLI example selects the Responses endpoint and disables hosted
  web search for that invocation. Keep user profile settings unchanged.
  Use the effective gateway output limit on the model card, in its details
  and in copied examples. Fall back to catalog metadata when needed. Bound
  each Claude Code example using `CLAUDE_CODE_MAX_OUTPUT_TOKENS`.
  Match the heading to the active client or API. Wrap long example lines
  on narrow screens without inserting breaks into the copied text.
- Show the amount and provenance of inherited cache and reasoning rates
  within the applicable tier. Reserve “Free” for a complete zero tariff.
  Keep long names, exact rates, currency and units readable together at
  320, 375 and 390 pixels, including after reloading a filtered catalog.
- Start agent authorization with billable calls and delegated management
  unchecked. Let people review the payer, shared limits, models, interfaces
  and duration before signing. Changing any boundary clears confirmation.
  A client-provided task description conveys no authority.
- Link to both operator documents from sign-in, registration, authorization,
  model discovery and funding. Label samples, missing support details and
  external replacements. Preview each language with the same operator
  fields used for publication. Keep drafts private and separate deployment
  settings from the versioned text.
- For unresolved charges, distinguish settlement from an active hold.
  Include a copyable public request reference and an available support
  channel. Render missing values as unknown. Keep internal identifiers and
  procurement amounts out of the customer view.
- Keep the workspace creation action keyboard accessible in both locales,
  including on small screens. Restore focus on dismissal. Limit installation
  controls to authorized sessions and make permission and loading errors
  recoverable without displaying invented configuration.
