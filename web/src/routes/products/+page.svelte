<script lang="ts">
  import { describeError } from "#lib/api/errors.ts";
  import { getCatalog } from "#lib/api/catalog.ts";
  import { getInventory, type ProductChanges, updateProduct } from "#lib/api/stock.ts";
  import type { ProductSummary } from "#lib/api/types.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import {
    type CatalogEntry,
    catalogEntries,
    type LinkPick,
    stagePick,
  } from "#lib/catalog-links.ts";
  import CatalogColorDialog from "#lib/components/products/CatalogColorDialog.svelte";
  import ProductList from "#lib/components/products/ProductList.svelte";
  import ProductTable from "#lib/components/products/ProductTable.svelte";
  import { reportUnsaved } from "#lib/leave-warning.svelte.ts";
  import { type RowEditing, RowSaves } from "#lib/product-saves.svelte.ts";
  import {
    changesFor,
    type Draft,
    type DraftField,
    draftOf,
    draftProblem,
    keepTyped,
    productRowId,
  } from "#lib/products.ts";
  import { viewport } from "#lib/viewport.svelte.ts";
  import { page as route } from "$app/state";
  import { tick } from "svelte";

  let items = $state<ProductSummary[] | null>(null);
  let drafts = $state<Record<number, Draft>>({});
  let failure = $state<string | null>(null);
  /** Why the products could not be re-read after a save. */
  let refreshFailure = $state<string | null>(null);
  const saves = new RowSaves();

  // The Catalog color dialog: the product it is open for, the cell that opened it, and the
  // catalog, read the first time it opens.
  let openId = $state<number | null>(null);
  let opener: HTMLElement | null = null;
  let entries = $state<CatalogEntry[] | null>(null);
  let storeAddress = $state<string | null>(null);
  let catalogFailure = $state<string | null>(null);
  const byUuid = $derived(new Map((entries ?? []).map((e) => [e.color.uuid, e])));
  const openProduct = $derived(items?.find((item) => item.product.id === openId)?.product);

  const canEdit = $derived(session.can("editor"));
  const screen = viewport();

  /** Takes a read of the products. Each row's draft takes the values read, except a field
   * holding typed text that is not saved, which keeps it. */
  function take(next: ProductSummary[]): void {
    const was = new Map((items ?? []).map((item) => [item.product.id, item.product]));
    drafts = Object.fromEntries(
      next.map((item) => {
        const id = item.product.id;
        const old = was.get(id);
        const draft = drafts[id];
        const fresh = draftOf(item.product);
        return [id, old && draft ? keepTyped(draft, draftOf(old), fresh) : fresh];
      }),
    );
    items = next;
  }

  async function load(): Promise<void> {
    failure = null;
    try {
      take(await getInventory());
    } catch (error) {
      failure = describeError(error);
      return;
    }
    await showLinked();
  }

  // On a phone, the product whose row is expanded.
  let expanded = $state<number | null>(null);

  /** Inventory's Edit product opens this page at a product (?product=<id>). On a phone, that
   * product's row is expanded and scrolled into view; nothing is searched for, so it shows.
   * An id that matches no product, or a wider screen, leaves the page as it is. */
  async function showLinked(): Promise<void> {
    const id = Number(route.url?.searchParams.get("product"));
    if (!screen.phone || !items?.some((item) => item.product.id === id)) return;
    expanded = id;
    await tick();
    document.getElementById(productRowId(id))?.scrollIntoView();
  }

  $effect(() => {
    void load();
    return () => saves.stop();
  });

  let page = $state<HTMLDivElement>();

  /** Whether a row has something unsaved: an invalid value, a failed save or one in flight.
   * Never for a Viewer, who edits nothing. */
  function unsaved(): boolean {
    if (!canEdit) return false;
    return Object.entries(drafts).some(
      ([id, draft]) => draftProblem(draft) !== null || saves.pending(Number(id)),
    );
  }

  // Leaving the page asks while a row has something unsaved.
  $effect(() => {
    if (page) return reportUnsaved(page, unsaved);
  });

  // Re-reads after a save count in order, so an older read never replaces a newer one.
  let reads = 0;

  /** Re-reads the products for the flags and figures a save changes, keeping typed text that
   * is not saved, on every row. */
  async function refresh(): Promise<void> {
    const read = ++reads;
    try {
      const next = await getInventory();
      if (read !== reads) return;
      take(next);
      refreshFailure = null;
    } catch (error) {
      if (read === reads) {
        refreshFailure = `Could not re-read the products. ${describeError(error)}`;
      }
    }
  }

  /** Each row's values being sent, while its save is in flight. */
  const sending = new Map<number, Draft>();

  function productOf(id: number) {
    return items?.find((item) => item.product.id === id)?.product;
  }

  /** A row's changes to send, or null when it is invalid or has none. A row left valid with
   * nothing to send no longer shows a failed save. */
  function rowChanges(id: number): ProductChanges | null {
    const product = productOf(id);
    const draft = drafts[id];
    if (!product || !draft || draftProblem(draft)) return null;
    const changes = changesFor(product, draft);
    if (!changes) saves.clearFailure(id);
    return changes;
  }

  /** Saves a row's changed fields in one request, when the whole row is valid. While the
   * row's save is in flight, this waits for it and then checks the row again. */
  function saveRow(id: number): void {
    saves.request(id, () => {
      const changes = rowChanges(id);
      if (!changes) return null;
      const sent = $state.snapshot(drafts[id]) as Draft;
      return async () => {
        sending.set(id, sent);
        let saved;
        try {
          saved = await updateProduct(id, changes);
        } finally {
          sending.delete(id);
        }
        drafts[id] = keepTyped(drafts[id], sent, draftOf(saved));
        items = (items ?? []).map((item) =>
          item.product.id === id ? { ...item, product: saved } : item,
        );
        void refresh();
      };
    });
  }

  /** Escape in a field: puts back the value being sent while the row's save is in flight,
   * else the saved value, so a change already sent is never undone. Sends nothing. Escape
   * on a name a waiting catalog pick set drops the pick too, so name and link agree. */
  function revert<F extends DraftField>(id: number, field: F): void {
    const product = productOf(id);
    const draft = drafts[id];
    if (!product || !draft) return;
    const back = (sending.get(id) ?? draftOf(product))[field];
    const pickedName = draft.picked_name;
    if (field === "display_name" && pickedName === draft.display_name && back !== pickedName) {
      draft.catalog_color = undefined;
      draft.picked_name = undefined;
    }
    draft[field] = back;
    rowChanges(id);
  }

  const editing: RowEditing = { save: saveRow, revert, status: (id) => saves.status(id) };

  async function loadCatalog(): Promise<void> {
    catalogFailure = null;
    try {
      const catalog = await getCatalog();
      entries = catalogEntries(catalog);
      storeAddress = catalog.store_address;
    } catch (error) {
      catalogFailure = `Could not read the catalog. ${describeError(error)}`;
    }
  }

  function openDialog(productId: number, from: HTMLElement): void {
    opener = from;
    openId = productId;
    if (!entries) void loadCatalog();
  }

  function closeDialog(): void {
    openId = null;
    opener?.focus();
  }

  /** The dialog's Save: the pick goes on the row's draft and the row saves at once. */
  function pick(change: LinkPick): void {
    if (openProduct) {
      const id = openProduct.id;
      const entry = typeof change === "string" ? byUuid.get(change) : undefined;
      stagePick(openProduct, drafts[id], change, entry);
      saveRow(id);
    }
    closeDialog();
  }
</script>

<svelte:head><title>Products · RollCall</title></svelte:head>

<div class="page" bind:this={page}>
  <div class="pagehead">
    <div>
      <h1>Products</h1>
      <p>
        Created automatically from the first tag of each product. Rename them, set when each counts
        as low on stock, nearly out or almost gone, give each a default price, and check which
        catalog color each one is.
      </p>
    </div>
  </div>

  {#if refreshFailure}<p role="alert" class="error">{refreshFailure}</p>{/if}

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {:else if !items}
    <p class="muted">Loading…</p>
  {:else if items.length === 0}
    <p class="muted">No products yet. Scan a spool's tag to add its product.</p>
  {:else if screen.phone}
    <ProductList
      {items}
      bind:expanded
      drafts={canEdit ? drafts : null}
      entries={byUuid}
      onopen={canEdit ? openDialog : undefined}
      editing={canEdit ? editing : undefined}
    />
  {:else}
    <ProductTable
      {items}
      drafts={canEdit ? drafts : null}
      entries={byUuid}
      onopen={canEdit ? openDialog : undefined}
      editing={canEdit ? editing : undefined}
    />
    <p class="muted foot">
      Low at: 0 turns the low-stock alert off. Nearly out: an open spool at or below this AMS % is
      marked nearly out. Almost gone: a lower AMS %, for when a spool is about to run out; 0 turns
      it off. Default price: what a spool of it costs, for its spools without a price of their own;
      empty for none. A product added by hand is merged into the real one when one of its tags is
      scanned. Catalog color: products get one from their tag's Bambu code; link the others by hand.
    </p>
  {/if}
</div>

{#if openProduct}
  <CatalogColorDialog
    product={openProduct}
    staged={drafts[openProduct.id]?.catalog_color}
    {entries}
    {storeAddress}
    failure={catalogFailure}
    me={session.user?.username ?? ""}
    onsave={pick}
    onclose={closeDialog}
    sheet={screen.phone}
  />
{/if}

<style>
  .pagehead p {
    max-width: 640px;
  }

  .foot {
    margin: 0;
    font-size: 13px;
  }
</style>
