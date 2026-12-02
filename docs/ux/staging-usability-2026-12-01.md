# Staging visual and usability review, December 1, 2026

The review followed a guest, a signed-in workspace member and an installation administrator through the hosted application. Browser captures used 1366, 800 and 390 CSS pixels at a viewport height of 850 pixels. The route inventory includes redirects, query variants and unavailable records. A rendered page establishes layout coverage. Task verification below records the interactions performed.

| Surface | Observable problem | Hosted verification |
| --- | --- | --- |
| Organization navigation (niu-t8rd) | Direct entries displayed a missing-page title and workspace context over actual organization data. | Hard-loaded overview, members, usage, request logs, a legacy activity entry and an unknown section in English and Chinese. The active section and organization title matched at all three widths. |
| API Explorer (niu-2gto) | Filtering the list could leave a different request ready to send, including a chargeable operation when the list was empty. | Filtered to one credits operation, then zero, then cleared the search. The request panel followed the result, disappeared and restored the original operation in sequence. |
| Public model details (niu-b542) | The visible model name and missing-model message were absent from primary heading navigation. | Two published model details and the unavailable state each exposed one primary heading. Both signed-in model details retained their shell heading hierarchy. The guest trial link carried the selected model into sign-in. |
| REST reference download (niu-caxn) | A download described as complete covered a smaller audience than the surrounding directory. | Read both language versions and downloaded the actual JSON. The directory linked 465 operation pages. The public file contained 270 HTTP operations on 214 paths. Both languages identified the release artifact for Provider and platform administration. |
| Provider connection dialogs (niu-dxkp) | Dismissal left keyboard focus on the document body. | Opened the nine available presets using Enter at each width. Escape and Cancel restored focus to the respective buttons. When a real directory update removed the opener, dismissal focused Add Provider. |
| Catalog empty states (niu-ua6) | The standalone catalog left most of the page blank below its missing-model and zero-result actions. | At desktop, intermediate and phone widths, missing-model regions grew from 287 pixels to 698, 722 and 738 pixels. Filtered regions grew to 549, 573 and 545 pixels. Browse models and Clear filters restored the populated list. |
| Provider directory readiness (niu-3cbc) | Two already-configured Providers appeared briefly as new connection choices. | Delayed the real directory response by two seconds. The original page offered 11 connection buttons before settling at nine. The updated page offered zero until the directory arrived, then nine. |

Verified staging product revision `ece6c3a7`.

## Additional journeys

- The public inventory sweep captured 994 entries at each width. Most were generated REST and SDK reference pages. Additional guest inspections covered both published model detail routes, a missing model, the registration and recovery forms and a branded missing-page response.
- The authenticated inventory exercised 328 route entries and query variants across two existing workspaces. Separate administrator captures covered 32 entries, including redirects. The interaction sweep opened 30 tab states, 47 menu states and nine Provider preset forms at each width.
- A workspace model trial reached the composer with the chosen model, workspace, key and displayed rate. Organization rename, customer creation and price revision dialogs were opened and dismissed. The appearance preference was saved, verified after reload and restored.
- Registration submission, email delivery, paid generation, price publication, destructive saves and real upstream credential provisioning were outside the verified journeys. The available catalog was populated. Private account screenshots are retained separately from the public repository.

## Follow-up journey review

Three further passes exercised sign-in continuity, keyboard and narrow-screen navigation, and organization member inspection. The authenticated layout pass covered seven organization, workspace and generation destinations at 320, 390 and 1366 CSS pixels. The narrow sign-in pass used English and Chinese on sign-in, registration and password recovery. Runtime observations came from the deployed application with actual staging data.

| Finding | Observed failure | End-to-end acceptance |
| --- | --- | --- |
| Recovery detour (niu-4lb4) | Visiting password recovery discarded the catalog trial destination. | Followed Try, opened recovery, returned with the email and model target retained, and signed in to the selected model. |
| Sign-in validation (niu-qrhc) | Invalid input left focus on the submit button. Its notice remained after correction. | An invalid email and a missing password each received focus and an associated error. Editing the other field preserved the notice. Editing the indicated field cleared it. |
| Off-canvas keyboard focus (niu-zltx) | Desktop keyboard navigation entered eight offscreen filter controls before reaching search. | Closed filters were skipped. Enter opened the drawer, choosing an image filter updated the URL, and Escape restored focus. Selecting a model and returning retained the search and filter on desktop and phone. Generation history could also be opened and dismissed from the keyboard. |
| Narrow authentication header (niu-zqna) | At 320 pixels the English sign-in header extended 38 pixels beyond the page. | All header controls fit one row at 320 pixels and both preference menus opened. The 18 page, locale and width combinations had no page overflow. |
| Member directory (niu-lz64) | Both displayed Chinese status terms returned zero results. Compact rows retained a separate top border on each cell. | The two queries returned all 2 active and 18 revoked entries in the existing directory. Clearing restored the full list. Each mobile member row retained a single separator. |
| Trial refresh (niu-6dbg) | Reloading an empty model trial reopened an unrelated saved transcript and changed the selected model. | After a real sign-in, the selected model survived a cold reload, a matching unsent draft survived another reload, and clearing the verification draft was acknowledged. Explicitly opening a saved chat still displayed its transcript. |

The 390-pixel customer access list, Provider model browser and unit economics report were also inspected with populated rows. Each stayed within the viewport and stacked cells had no top border.

The combined staging product revision was `8cbad601`. Password recovery email delivery and paid model invocation were outside these exercises. Private account and conversation captures are kept outside the public tree.

## Directory navigation and task recovery

| Journey | Reproduced on staging | Verified after repair |
| --- | --- | --- |
| Public and workspace model directories (niu-ayj.49) | Searching for one model and then choosing Models in the public header left one result under the bare catalog URL. Reloading the identical URL showed two. | Search, image input and name order survived detail navigation and reload. Opening the bare catalog restored the full list and default order. Browser Back and Forward restored their respective states. The signed-in workspace breadcrumb also carried the filters. |
| API Explorer (niu-2gto) | Filtering to model discovery displayed GET /v1/models, while the sign-in link targeted the unfiltered explorer. Reloading changed the request to POST /v1/chat/completions. | The query and group survived opening the full reference, browser Back, reload and an actual sign-in. The selected request remained GET /v1/models. An unmatched query stayed empty across reload. |
| Customer directory (niu-vjf6) | Searching for a customer, opening that account and using browser Back dropped the active search. | The query, customer type and matching records survived Back and reload. The desktop parent breadcrumb also restored them after switching detail tabs. Clearing an unmatched filter restored a populated list. |

At 320 CSS pixels the missing-model return link kept an unmatched search. Clearing it restored both published models, retained the chosen sort and focused search. Both empty views fit the viewport.

The public journeys and customer directory were exercised at 390 and 1366 CSS pixels. Verification inspected the actual staging responses and rendered controls. No model invocation or customer mutation was submitted. The combined staging product revision was `ea324ea7`.

## Workspace request and charge inspection

Three further passes followed a charge from Usage into its log, tested record navigation and recovery, and compared actual phone and desktop pricing layouts.

| Finding | Reproduced on staging | Hosted acceptance |
| --- | --- | --- |
| Request search and inspection (niu-ayj.27) | An unmatched search became three rows on refresh. Opening a row and pressing Back skipped the log entirely. The model button also returned focus to the containing row, and an unavailable deep link only offered Retry. | An unmatched search survived reload. Clearing it restored the full log and focused search. With two matching records, opening one and choosing Next created just one detail history entry. Back restored the filtered log, Forward restored the second request, and both direct and unavailable links could be dismissed in place. Exercised at 320 and 1366 CSS pixels. A separate rapid keyboard stress pass opened and immediately dismissed the sheet five consecutive times each at 390 and 1366px. |
| Request status fit (niu-ayj.27) | The phone status cell had an 84px width and 96px scroll width. A visible ellipsis followed the completed status. | The first fix clipped AM/PM on a 320px screen. The final layout wrapped the full timestamp under the model name. Measured every populated status in the workspace log at 320, 390, 800 and 1366 CSS pixels. Checked the compact overview and cross-workspace log at 390px. |
| Workspace base rates (niu-fzkj) | Three rate columns occupied 306px inside a 288px container on a 320px phone. The output column and explanatory note extended beyond the right edge. | At 320, 390, 800 and 1366 CSS pixels in English and Chinese, all three models and the input and output headings fit. The note was associated with the table and remained outside the scroll container. |

The existing charge breakdown linked to two matching requests. The displayed charge agreed between list and detail, and both exported CSV records showed zero USD nanounits. The workspace had no issued usage statement to inspect. No model request was sent and no billing record was changed. Combined staging product revision `79fbe3e5`.
