<script lang="ts">
  // Products on a phone: one compact row per product that expands in place, one at a time,
  // in the phone design language of Spools and Inventory (docs/mockups/mobile-web/
  // PhoneSpools.html, PhoneInventory-Filter.dc.html).
  import type { ProductSummary } from "#lib/api/types.ts";
  import type { CatalogEntry } from "#lib/catalog-links.ts";
  import ProductValues from "#lib/components/products/ProductValues.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { hexText } from "#lib/format.ts";
  import { spoolsLink } from "#lib/inventory.ts";
  import type { RowEditing } from "#lib/product-saves.svelte.ts";
  import { type Draft, draftFault, spoolCount } from "#lib/products.ts";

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

  /** Expands a row, or collapses it when it is the expanded one. Either way the field left
   * in the expanded row is left first, so it saves; a tap on a header doesn't always move
   * focus (Safari on iOS). A row then holding an invalid value stays expanded. */
  function toggle(id: number): void {
    const focused = document.activeElement;
    if (expanded !== null && focused instanceof HTMLElement) {
      if (document.getElementById(`product-detail-${expanded}`)?.contains(focused)) {
        focused.blur();
      }
    }
    const draft = expanded === null ? undefined : drafts?.[expanded];
    if (draft && draftFault(draft)) return;
    expanded = expanded === id ? null : id;
  }

  let query = $state("");
  /** The products that match the search, in the list's order: on the display name, the
   * filament type or the hex color, ignoring case and a leading "#". The expanded row stays
   * while it holds an invalid value, so its error stays in sight. */
  const shown = $derived.by(() => {
    const text = query.trim().toLowerCase().replace(/^#/, "");
    return items.filter(
      ({ product }) =>
        [product.display_name, product.filament_type, hexText(product.color_rgba)].some((field) =>
          field.toLowerCase().includes(text),
        ) || invalid(product.id),
    );
  });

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
  <ul class="list" aria-label="Products">
    {#each shown as item (item.product.id)}
      {@const product = item.product}
      {@const count = spoolCount(item)}
      {@const open = expanded === product.id}
      <li class:open id="product-{product.id}">
        <button
          type="button"
          class="row"
          aria-expanded={open}
          aria-controls="product-detail-{product.id}"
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
          <span class="count mono" aria-label="{count} {count === 1 ? 'spool' : 'spools'}"
            >{count}</span
          >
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
          <div class="detail" id="product-detail-{product.id}">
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
