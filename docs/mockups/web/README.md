# Web app mockups

Mockups for the M2 web app pages (Server: web UI in the archived spec, [docs/archive/SPEC-v1.md](../../archive/SPEC-v1.md), as background), in the chosen style, direction A ("Workshop"). Build the M2 part 6 and 7 pages from these.

The live, clickable version is the Claude design canvas "RollCall — Inventory page style samples", which is private to the owner. It also holds the two rejected directions, B (Ledger) and C (Shelf). They are not copied here.

## What is authoritative

- **The spec wins.** These are pictures of the spec, not changes to it. Anything below under [Beyond the spec](#beyond-the-spec) needs the owner's approval and a spec change before it is built.
- **Layout, hierarchy, copy and tokens** come from the mockups. Match them.
- **Sample data is fake.** Product names, colors, counts, dates, users and devices are made up to fill the screens. Swatch colors approximate Bambu's and were not read from real tags.

## Pages

| Mockup | Route | Spec page | Minimum role |
| --- | --- | --- | --- |
| [Inventory.dc.html](Inventory.dc.html) | `/` | Inventory | Viewer |
| [Spools.dc.html](Spools.dc.html) | `/spools` | Spools | Viewer (edits: Editor) |
| [SpoolDetail.dc.html](SpoolDetail.dc.html) | `/spools/{id}` | Spool detail | Viewer (actions, undo, edits: Editor) |
| [Products.html](Products.html) | `/products` | Products (catalog color: #74) | Viewer (edits and catalog links: Editor) |
| [Review.dc.html](Review.dc.html) | `/review` | Review | Viewer (resolve: Editor) |
| [Activity.dc.html](Activity.dc.html) | `/activity` | Activity | Viewer (undo: Editor) |
| [Devices.dc.html](Devices.dc.html) | `/devices` | Devices | Admin |
| [Users.html](Users.html) | `/users` | Users, with the Requester checkbox and badge (#75) | Admin |
| [Account.dc.html](Account.dc.html) | `/account` | Account | Viewer |
| [SignIn.dc.html](SignIn.dc.html) | `/login` | Sign in | None |
| [Catalog.html](Catalog.html) | `/catalog` | Catalog (#73, #74) | Viewer (Refresh now in the empty state: Admin) |
| [SettingsCatalog.html](SettingsCatalog.html) | `/settings` | Settings, Catalog card (#73, #74) | Admin |
| [RequestsList.html](RequestsList.html) | `/requests` | Requests (#75) | Viewer who is a Requester (own requests); Editor (every request) |
| [RequestForm.html](RequestForm.html) | `/requests/new`, `/requests/{id}/edit` | New request, Edit request (#75) | Requester (edit: own request, while Submitted) |
| [RequestDetail.html](RequestDetail.html) | `/requests/{id}` | Request detail (#75) | Requester (own request); Editor (every request, change priority) |
| [ShoppingList.html](ShoppingList.html) | `/shopping-list` | Shopping list (#78, #186) | Viewer (actions: Editor; suggest: Viewer) |
| [Printer.html](Printer.html) | `/printer` | Printer (#80, #352): each printer's current print job with its request or "Link to a request", then Recent print jobs, each with its request and link, unlink and result correction (#355), and once ended the grams it used per spool with their source, the AMS figure and estimate beside them, and Correct (#356) | Editor |
| [RequestPrintJobs.html](RequestPrintJobs.html) | `/requests/{id}` | Request detail's Print jobs section, its "k of N printed" badge and the "Next to print on …" action with the job count (#80, #353); unlinking, correcting and linking its jobs, and the confirm before a lowered job count finishes it (#355); each ended job's grams per spool, with Correct (#356) | Requester (own request's jobs and badge, no grams); Editor (mark, job count, fix jobs, grams) |
| [InventoryOnOrder.html](InventoryOnOrder.html) | `/` | Inventory with each product's on order (#323) | Viewer |

The routes are the ones already in `web/src/lib/nav.ts`, except `/catalog`, which #73 adds.

The two Catalog mockups, the Products mockup, the Requests and Users mockups (#75) the Shopping list mockup (#186) the Printer mockup (#352), the Request print jobs mockup (#353) and the Inventory on order mockup (#323) are plain HTML, unlike the `.dc.html` files: open them straight in a browser. Each has a Mockup controls panel to switch the theme, the role or the state (before the first sync, or a failed sync). The phone version of the Catalog page is in [../mobile-web/PhoneCatalog.html](../mobile-web/PhoneCatalog.html). Where they differ from #73, the issue wins: the sample sync times show 03:12, but scheduled syncs run at 04:00. The mockups are drawn for an Admin, so every control is visible. Hide the controls a role does not allow, as the spec says.

One layout difference from the current nav: the mockups take Account out of the nav links and reach it from the account button (initial and username) at the right of the header.

## Reading a `.dc.html` file

Each file is one page: plain HTML and CSS, plus a small template layer. The files need the design canvas runtime (`support.js`) to render, so opening them straight from disk shows the raw template. Read them as source:

- `<helmet><style>` holds the page CSS. The `.light` / `.dark` blocks are the tokens, also collected in [tokens.css](tokens.css).
- `{{name}}` inserts a value from `renderVals()` in the `<script type="text/x-dc">` block at the bottom.
- `<sc-for list="{{items}}" as="p">` repeats its contents for each item; `<sc-if value="{{cond}}">` shows its contents when the value is true.
- `renderVals()` holds the sample data and the interaction logic (filters, sort, selection, undo). Treat it as behavior notes, not code to port.
- `href="Spools.dc.html"` links stand for routes in the table above.

## Design rules

- **Theme:** light and dark, with a toggle in the header (sun/moon icon button). Tokens are in [tokens.css](tokens.css). `web/src/app.css` already has base light and dark CSS; replace its values with these tokens in part 6.
- **Type:** Space Grotesk for headings and product names, Inter for body text, JetBrains Mono for counts, percentages, color hex, IDs and dates.
- **Header:** logo and name, the nav as pill links (active = filled with `--text`), Review with a count badge in `--accent`, then the theme toggle and an account button. It wraps on narrow screens.
- **Spool swatch:** a ring (thick border in the tag's RGBA color, hole in `--bg`), drawn the same way for every color. Light mode uses a drop shadow outside and a small inner shadow in the hole. Dark mode uses a gap in the surface color, a thin light rim and a soft glow, both outside and around the hole. Small rings in tables (`.ring.sm`) use thinner lines in dark mode. The aim is for white to stay visible on light cards and black on dark ones.
- **State chips:** Sealed = filled with `--text`; Open = `--chip` with a border; Used up = dashed outline in `--muted`. Labels are uppercase. The UI says "Used up" for the `empty` state.
- **Low stock / flagged:** `--lowbg` with `--lowtext`.
- **% left bars:** an 8 px bar on `--track`, filled with `--fill` or, below the nearly-out cutoff, `--fillLow`, with the number in mono beside it. When the AMS has not reported an open spool, show "Not seen by the AMS" instead of a bar.
- **Touch targets** are at least 44 px; buttons and filters are real `<button>` elements; tables sit in a horizontally scrolling box on phones.
- **Inventory** has a Cards / List switch. Cards show the three counts and one bar per open spool; List is the same data as a table.

## Beyond the spec: decisions

The mockups showed things the spec did not cover. The owner decided on 1 to 8 on 2026-11-05 and on 9 on 2026-11-18, and the spec now includes the approved ones.

| # | Mockup feature | Decision |
| --- | --- | --- |
| 1 | Inventory: % left for each open spool, and an "Open, nearly out" summary tile | **Build.** `GET /inventory` returns each open spool's `remaining_pct` and a nearly-out flag. Bars stay empty ("Not seen by the AMS") until M5 fills `remaining_pct`. |
| 2 | The 15% "nearly out" cutoff | **Per product:** a new `nearly_out_pct` on each product (default 15), edited on the Products page, next to a lower `almost_gone_pct` (default 5; 0 is off), which must be lower than it. The tile counts open spools at or below their own product's cutoff, so its label is "Open, nearly out" rather than "under 15%". |
| 3 | Spool detail: grams left | **Build:** remaining % of the tag's spool weight. Empty until M5. |
| 4 | Spool detail: a backdating field for manual actions | **Not built.** Manual actions record the current time. |
| 5 | Review: a "Bring back" banner after resolving an item | **Build** for Accept and dismiss (new `unaccept` and `restore` endpoints). An Undo cannot be brought back, because undoing an undo is refused. |
| 6 | Account: a password length meter | **Build.** |
| 7 | Devices: the AMS slot strip on the printer card | **Build** with the Devices page; it shows real slots once printers arrive in M5. |
| 8 | Users: a short description of each role | **Build.** |
| 9 | Request form and detail: Find in store on a catalog-color filament choice (#75, 2026-11-18) | **Build**, with #74's store link as it is. |

Also decided:

- **Theme:** the header control offers **Light, Dark and System** (follow the device), remembered in the browser. The mockups show only a light/dark toggle.
- **Fonts:** the Content Security Policy only allows files the app serves, so Space Grotesk, Inter and JetBrains Mono are bundled with the app (they are under the SIL Open Font License) instead of loaded from Google Fonts.
