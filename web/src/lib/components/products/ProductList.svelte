<script lang="ts">
  // Products at every width: one compact row per product that expands in place, one at a time,
  // in the phone design language of Spools and Inventory (docs/mockups/mobile-web/
  // PhoneSpools.html, PhoneInventory-Filter.dc.html).
  import type { ProductSummary } from "#lib/api/types.ts";
  import type { CatalogEntry } from "#lib/catalog-links.ts";
  import CatalogColorName from "#lib/components/products/CatalogColorName.svelte";
  import ProductValues from "#lib/components/products/ProductValues.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { hexText } from "#lib/format.ts";
  import { spoolsLink } from "#lib/inventory.ts";
  import type { RowEditing } from "#lib/product-saves.svelte.ts";
  import {
    type Draft,
    draftFault,
    matchesSearch,
    nearlyOutCount,
    productDetailId,
    productRowId,
    spoolCount,
  } from "#lib/products.ts";
  import { viewport } from "#lib/viewport.svelte.ts";

  interface Props {
    items: ProductSummary[];
    /** The ID of the product whose row is expanded, or null when none is. */
    expanded?: number | null;
    /** Editable values by product ID; null shows the saved values read-only (Viewers). */
    drafts?: Record<number, Draft> | null;
    /** Catalog colors by UUID, for a staged catalog color. */
    entries?: Map<string, CatalogEntry>;
    /** Opens the Catalog color dialog; absent for Viewers. */
    onopen?: (productId: number, opener: HTMLElement) => void;
    /** Saving a row's fields; absent for Viewers. */
    editing?: RowEditing;
  }

  let {
    items,
    expanded = $bindable(null),
    drafts = null,
    entries,
    onopen,
    editing,
  }: Props = $props();

  /** Over phone width the collapsed rows show more, under a heading row. */
  const screen = viewport();

  /** Expands a row, or collapses it when it is the expanded one. Either way the field left
   * in the expanded row is left first, so it saves; a tap on a header doesn't always move
   * focus (Safari on iOS). A row then holding an invalid value stays expanded. */
  function toggle(id: number): void {
    const focused = document.activeElement;
    if (expanded !== null && focused instanceof HTMLElement) {
      if (document.getElementById(productDetailId(expanded))?.contains(focused)) {
        focused.blur();
      }
    }
    const draft = expanded === null ? undefined : drafts?.[expanded];
    if (draft && draftFault(draft)) return;
    expanded = expanded === id ? null : id;
  }

  let query = $state("");
  /** The products that match the search, in the list's order. The expanded row stays while
   * it holds an invalid value, so its error stays in sight. */
  const shown = $derived(
    items.filter(({ product }) => matchesSearch(product, query) || invalid(product.id)),
  );

  /** Whether a product's row is expanded holding an invalid value. */
  function invalid(id: number): boolean {
    const draft = expanded === id ? drafts?.[id] : undefined;
    return draft !== undefined && draftFault(draft) !== null;
  }
</script>

<label class="search">
  <svg
    width="18"
    height="18"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="2.2"
    aria-hidden="true"
  >
    <circle cx="11" cy="11" r="7"></circle>
    <path d="M20 20l-3.5-3.5"></path>
  </svg>
  <input
    type="search"
    aria-label="Search name or color"
    placeholder="Search name or color"
    bind:value={query}
  />
</label>

{#if shown.length === 0}
  <p class="muted">No products match.</p>
{:else}
  <ul class="list" class:wide={!screen.phone} aria-label="Products">
    {#if !screen.phone}
      <!-- Names the columns for sight, and is hidden from assistive technology, so the list
       stays a list of products; each row's cells carry their own labels. -->
      <li class="heading" aria-hidden="true">
        <span class="product">Product</span>
        <span class="catalog">Catalog color</span>
        <span>Flags</span>
        <span class="count">Spools</span>
        <span class="onorder">On order</span>
      </li>
    {/if}
    {#each shown as item (item.product.id)}
      {@const product = item.product}
      {@const count = spoolCount(item)}
      {@const nearly = nearlyOutCount(item)}
      {@const open = expanded === product.id}
      {@const detailId = productDetailId(product.id)}
      <li class:open id={productRowId(product.id)}>
        <button
          type="button"
          class="row"
          aria-expanded={open}
          aria-controls={detailId}
          onclick={() => toggle(product.id)}
        >
          <Ring rgba={product.color_rgba} size="sm" />
          <span class="text">
            <span class="name">{product.display_name}</span>
            <span class="meta">
              <span class="mono">{product.filament_type} · #{hexText(product.color_rgba)}</span>
              {#if product.provisional}<span class="badge-hand">By hand</span>{/if}
            </span>
          </span>
          {#if !screen.phone}
            <span class="catalog"
              ><span class="sr-only">Catalog color:</span><CatalogColorName
                link={product.catalog_link}
              /></span
            >
            <span class="flags">
              {#if item.low_stock}<span class="badge-low">LOW</span>{/if}
              {#if nearly > 0}<span class="badge-low">{nearly} nearly out</span>{/if}
            </span>
          {/if}
          <span class="count mono" aria-label="{count} {count === 1 ? 'spool' : 'spools'}"
            >{count}</span
          >
          {#if !screen.phone}
            <span
              class="onorder mono"
              class:none={item.on_order === 0}
              aria-label="{item.on_order} on order">{item.on_order}</span
            >
          {/if}
          <svg
            class="chev"
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.4"
            aria-hidden="true"
          >
            <path d="M6 9l6 6 6-6"></path>
          </svg>
        </button>
        {#if open}
          <div class="detail" id={detailId}>
            <ProductValues
              {item}
              draft={drafts?.[product.id]}
              {entries}
              {editing}
              onopen={onopen ? (opener) => onopen(product.id, opener) : undefined}
            />
            <a class="button" href={spoolsLink(product.display_name)}>View spools</a>
          </div>
        {/if}
      </li>
    {/each}
  </ul>
{/if}

<style>
  .search {
    position: relative;
    display: block;
    margin-bottom: 10px;
  }

  .search svg {
    position: absolute;
    left: 12px;
    top: 50%;
    transform: translateY(-50%);
    color: var(--muted);
  }

  .search input {
    width: 100%;
    min-height: 44px;
    padding-left: 38px;
    box-sizing: border-box;
  }

  .list {
    margin: 0;
    padding: 0;
    list-style: none;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 14px;
    overflow: hidden;
  }

  li + li {
    border-top: 1px solid var(--line);
  }

  li.open {
    background: var(--bg);
  }

  .row {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) auto 16px;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 64px;
    padding: 10px 12px 10px 14px;
    border: 0;
    border-radius: 0;
    background: transparent;
    text-align: left;
    font-weight: 400;
  }

  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .name {
    font-family: var(--font-head);
    font-size: 15px;
    font-weight: 600;
    line-height: 1.25;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--muted);
  }

  .meta .badge-hand {
    font-size: 10px;
    padding: 0 6px;
  }

  .count {
    font-size: 16px;
    font-weight: 700;
  }

  /* Over phone width: more columns, named by the heading row. Below 900px the catalog color
   * and on order leave, so the row fits a tablet's 768px (both are in the expanded row). */
  .wide .row,
  .heading {
    grid-template-columns: 30px minmax(0, 2fr) minmax(0, 1.3fr) 170px 56px 64px 16px;
    gap: 14px;
    padding: 10px 16px;
  }

  .heading {
    display: grid;
    align-items: end;
    padding-top: 8px;
    padding-bottom: 8px;
    color: var(--muted);
  }

  .heading .product {
    grid-column: 1 / 3;
  }

  .heading > span {
    font-family: var(--font-body);
    font-size: 12px;
    font-weight: 700;
  }

  .wide .count,
  .onorder {
    text-align: center;
  }

  .catalog {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .flags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .onorder {
    font-size: 16px;
    font-weight: 700;
  }

  .onorder.none {
    color: var(--muted);
  }

  @media (max-width: 900px) {
    .wide .row,
    .heading {
      grid-template-columns: 30px minmax(0, 1fr) 170px 56px 16px;
    }

    .catalog,
    .onorder {
      display: none;
    }
  }

  .chev {
    color: var(--muted);
    transition: transform 0.15s;
  }

  li.open .chev {
    transform: rotate(180deg);
  }

  .detail {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 2px 14px 14px 54px;
  }

  .detail .button {
    width: 100%;
    box-sizing: border-box;
  }
</style>
