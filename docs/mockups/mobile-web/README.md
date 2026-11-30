# Phone web app mockups

Mockups for the web app on a phone-sized screen, as the phone app shows it: the bottom bar, the menu, the Account page with the theme choice, and the Inventory page. They follow the style and tokens of the web mockups ([../web/README.md](../web/README.md), [../web/tokens.css](../web/tokens.css)) and the Scan screen mockups ([../mobile-scanner/](../mobile-scanner/README.md)).

**Open [index.html](index.html) in a browser first.** It shows the four screens side by side at phone size, working: search, filters, expanding rows, the menu, the Light / Dark preview switch at the top right. It is built from the four `.dc.html` files below and needs nothing else (fonts load from Google Fonts when online). The `.dc.html` files are the sources; how to read them is in [../web/README.md](../web/README.md#reading-a-dchtml-file). Sample data is fake.

## Files

| Mockup | Shows |
| --- | --- |
| [PhoneInventory-Filter.dc.html](PhoneInventory-Filter.dc.html) | Inventory on a phone: the bottom bar, search and Filter, quick filters, compact rows that expand |
| [PhoneFilterSheet.dc.html](PhoneFilterSheet.dc.html) | The same page with the filter sheet open (PLA and PETG picked) |
| [PhoneMenu.dc.html](PhoneMenu.dc.html) | The menu, opened from the bottom bar |
| [PhoneAccount.dc.html](PhoneAccount.dc.html) | Account, with the Appearance (theme) choice |
| [index.html](index.html) | All four in one page, interactive |
| [PhoneCatalog.html](PhoneCatalog.html) | The Catalog page (#73) on a phone: search and Filter, the filter sheet, filament lines that collapse and color rows that expand, Catalog in the menu after Products, and the state before the first sync. Plain HTML: open it straight in a browser. It is not part of `index.html` |
| [PhoneRequestsList.html](PhoneRequestsList.html) | Requests (#75) on a phone. Plain HTML, not part of `index.html` |
| [PhoneRequestForm.html](PhoneRequestForm.html) | New and Edit request (#75) on a phone, with the filament choice picker. Plain HTML, not part of `index.html` |
| [PhoneRequestDetail.html](PhoneRequestDetail.html) | Request detail (#75) on a phone. Plain HTML, not part of `index.html` |
| [PhoneSpools.html](PhoneSpools.html) | Spools (#175) on a phone: search and Filter (State and Type in a sheet), compact rows that expand one at a time, a checkbox per row for Editors, and the Move bar pinned above the bottom bar while spools are ticked. Plain HTML, not part of `index.html` |
| [PhoneUsers.html](PhoneUsers.html) | Users on a phone, with the Requester checkbox and badge (#75). Plain HTML, not part of `index.html` |
| [PhoneShoppingList.html](PhoneShoppingList.html) | The Shopping list (#78, #186) on a phone: filament lines that collapse, as on the phone Catalog page, each with its total to buy, then Not in the catalog; compact rows that expand one at a time, as on Spools, to the item's reasons and Find in store. Plain HTML, not part of `index.html` |
| [PhonePrinter.html](PhonePrinter.html) | The Printer page (#80, #352) on a phone, for Editors and Admins: one printer as a single panel, or several as stacked cards, each with its current print job (name, state, progress from layer 1, layer k of N, time left, the AMS slot in use, and its request or "Link to a request") and greyed with "Last report *time*" while its link is down; then Recent print jobs, newest first, with a printer filter when there are several, each with its request, link or unlink and result correction (#355), and once ended its grams per spool with Correct (#356). Plain HTML, not part of `index.html` |
| [PhoneRequestPrintJobs.html](PhoneRequestPrintJobs.html) | The request's Print jobs section (#80, #353) on a phone: its print jobs per attempt, the "k of N printed · j failed" badge while the attempt has a job, and, for Editors and Admins, the printers it is Next to print on, the job count and the "Next to print on …" sheet, unlinking, correcting and linking its print jobs and the confirm before a lowered job count finishes it (#355), and each ended print job's grams per spool with Correct (#356); a Requester sees no grams. Plain HTML, not part of `index.html` |

## When this layout applies

On phone-sized screens only (the phone app, or a narrow browser). Tablet and desktop keep today's header with the nav across the top, and Inventory keeps its Cards / List choice there.

## Shell

- **Top:** the RollCall mark and the page title. Nothing else.
- **Bottom bar**, on every page: **Menu** at the far left, the page's action in the centre, and the signed-in user (initial and name) at the far right, which opens Account. The centre follows the page (#171). On Inventory and Spools: with Scan available (the paired Android app), a raised round **Scan** button, with a smaller labelled **Add spool** beside it for Editors and above; without Scan, a single **+ Add spool** for Editors and above. On the Requests list and a request: **+ New request**. On Users: **+ New user**, which opens the new-user form. Everywhere else the centre is empty. Scan opens the Scan screen ([../mobile-scanner/](../mobile-scanner/README.md)).
- **Menu:** a sheet that rises from the bottom over a dimmed page. First a row of shortcuts (#171): **Scanner** when Scan is available and **Add spool** for Editors and above; a lone one spans the row, and with neither there is no row. Then large buttons in two columns: Inventory, Spools, Products, Review (with its count), Shopping list, Activity; then an **Admin** row of smaller buttons: Devices, Users, Settings. Items the user's role does not allow are hidden. The current page is filled in. The Menu button turns into **Close** while the sheet is open; tapping the dimmed page also closes it.

## Account

- **Appearance:** three large buttons, Light / Dark / System. **Saved per device** (owner, 2026-11-10): each phone and browser keeps its own choice, as the header control does today. The theme control leaves the header (and the Scan screen's header) once it is here.
- **Change password** (opens the existing form), **This phone** (shows Paired, and opens the phone's pairing), then **Sign out**.

## Inventory

From the top:

1. **Search** ("Search name or color") and a **Filter** button on one row. The Filter button turns dark and shows a count while any filter is on.
2. **Quick filters:** "Low stock" and "Nearly out" chips, each with its count in an orange badge. Tapping one shows only those products; tapping again turns it off. When types are picked in the filter sheet, one chip summarises them (see below) with an ✕ to clear it, followed by **Clear**.
3. **The list** (the only layout on a phone, no Cards / List switch):
   - Header row: the count ("All 11" or "5 of 11"), then **Sealed**, **Open** and **Used** with their totals under each heading.
   - Each row: the color ring, the name (up to two lines), then a LOW tag when it applies and the type and color in mono ("PLA · #000000"), then the three counts in fixed columns, and a chevron.
   - **Tapping a row expands it** in place (only one at a time): one bar per open spool with its % left (orange when nearly out, "Not seen by the AMS" when unknown, "None open"), the low-stock rule ("At 2 sealed or fewer" or Off), the status (LOW · ≤2, OK or Alert off), the source (From tag or Added by hand), and **View spools** and **Edit product** buttons.
   - **Only products on hand are listed:** a product with no sealed or open spools does not appear. Its used-up spools stay on Spools, and the product stays on Products.

**Filter sheet** (rises from the bottom):

- **Type:** a chip per filament type you have, with its product count, most common first. Types with nothing on hand are not shown. Several can be picked. Picking every type is the same as picking none.
- **Show:** Low stock only (the same filter as the quick chip).
- **Sort:** Low first, Name, Most stock.
- **Clear** and **Show N products** at the bottom.

The type chip on the page summarises the choice so it never grows: one or two types by name ("PLA, PETG"), "All but ABS" when one is left out, otherwise "5 types". Tapping the chip's label reopens the sheet.

## Spec changes these need

The spec already lists **Phone bottom bar** and **Theme choice in Account** under Future enhancements. These mockups show how they look. The rest is new and needs the owner's approval and an issue describing the change before it is built:

1. **Inventory on a phone:** the compact rows with expanding detail instead of cards, and no Cards / List switch.
2. **Filtering:** search, the filter sheet (several types at once, Low stock only, the three sorts) and the Low stock / Nearly out quick filters, instead of the type chips and the sort button.
3. **Inventory lists only products on hand**, on every screen size. Today it also lists products whose spools are all used up.
4. **This phone** on Account, linking to the phone's pairing.
