<script lang="ts">
  import type { Product, ProductSummary } from "#lib/api/types.ts";
  import type { CatalogEntry } from "#lib/catalog-links.ts";
  import CatalogColorCell from "#lib/components/products/CatalogColorCell.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { hexText } from "#lib/format.ts";
  import { currencySymbol, formatPrice } from "#lib/money.ts";
  import { type RowEditing, statusText } from "#lib/product-saves.svelte.ts";
  import {
    type Draft,
    type DraftField,
    draftFault,
    onOrderCell,
    sourceText,
    spoolCount,
  } from "#lib/products.ts";

  interface Props {
    items: ProductSummary[];
    /** Editable values by product ID; null shows the saved values read-only (Viewers). */
    drafts: Record<number, Draft> | null;
    /** Catalog colors by UUID, for a staged catalog color; empty until the catalog is read. */
    entries?: Map<string, CatalogEntry>;
    /** Opens the Catalog color dialog; absent for Viewers. */
    onopen?: (productId: number, opener: HTMLElement) => void;
    /** Saving a row's fields; absent for Viewers. */
    editing?: RowEditing;
  }

  let { items, drafts, entries = new Map(), onopen, editing }: Props = $props();

  /** A field's handlers: leaving it, or Enter in it, saves its row, and focus stays put.
   * Escape puts its value back. */
  function fieldHandlers(product: Product, field: DraftField) {
    return {
      onblur: () => editing?.save(product.id),
      onkeydown: (event: KeyboardEvent) => {
        if (event.key === "Enter") editing?.save(product.id);
        if (event.key === "Escape") editing?.revert(product.id, field);
      },
    };
  }
</script>

<div class="tablebox">
  <table>
    <thead>
      <tr>
        <th scope="col" class="name">Display name</th>
        <th scope="col">Type</th>
        <th scope="col">Color</th>
        <th scope="col">Catalog color</th>
        <th scope="col">Spools</th>
        <th scope="col">On order</th>
        <th scope="col">Low at ≤ (sealed)</th>
        <th scope="col">Nearly out at ≤</th>
        <th scope="col">Almost gone at ≤</th>
        <th scope="col">Default price</th>
        <th scope="col">Source</th>
      </tr>
    </thead>
    <tbody>
      {#each items as item (item.product.id)}
        {@const product = item.product}
        {@const draft = drafts?.[product.id]}
        {@const fault = draft ? draftFault(draft) : null}
        <tr>
          <td>
            <div class="named">
              <Ring rgba={product.color_rgba} size="sm" />
              {#if draft}
                <label class="grow">
                  <span class="sr-only">Display name for #{hexText(product.color_rgba)}</span>
                  <input
                    class="title"
                    type="text"
                    maxlength="100"
                    aria-invalid={fault?.field === "display_name"}
                    bind:value={draft.display_name}
                    {...fieldHandlers(product, "display_name")}
                  />
                </label>
              {:else}
                <span class="title">{product.display_name}</span>
              {/if}
            </div>
            {#if draft}
              {@const status = editing?.status(product.id)}
              {@const failing = fault !== null || status?.kind === "failed"}
              <p role="status" class="rowstatus" class:error={failing} class:muted={!failing}>
                {statusText(fault?.text ?? null, status)}
              </p>
            {/if}
          </td>
          <td class="mono muted">{product.filament_type}</td>
          <td class="mono muted">#{hexText(product.color_rgba)}</td>
          <td class="catalog">
            <CatalogColorCell
              productName={product.display_name}
              link={product.catalog_link}
              staged={draft?.catalog_color}
              stagedEntry={draft?.catalog_color ? entries.get(draft.catalog_color) : undefined}
              onopen={onopen ? (opener) => onopen(product.id, opener) : undefined}
            />
          </td>
          <td class="mono strong">{spoolCount(item)}</td>
          <td class="mono" class:muted={item.on_order === 0}>{onOrderCell(item)}</td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only">Low-stock threshold for {product.display_name}</span>
                <input
                  type="number"
                  min="0"
                  max="1000"
                  step="1"
                  aria-invalid={fault?.field === "low_stock_threshold"}
                  bind:value={draft.low_stock_threshold}
                  {...fieldHandlers(product, "low_stock_threshold")}
                />
                {#if draft.low_stock_threshold === 0}<span class="muted small">off</span>{/if}
              </label>
            {:else}
              <span class="mono">{product.low_stock_threshold || "off"}</span>
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only">Nearly-out % for {product.display_name}</span>
                <input
                  type="number"
                  min="0"
                  max="100"
                  step="1"
                  aria-invalid={fault?.field === "nearly_out_pct"}
                  bind:value={draft.nearly_out_pct}
                  {...fieldHandlers(product, "nearly_out_pct")}
                />
                <span class="muted small">%</span>
              </label>
            {:else}
              <span class="mono">{product.nearly_out_pct}%</span>
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only">Almost-gone % for {product.display_name}</span>
                <input
                  type="number"
                  min="0"
                  max="100"
                  step="1"
                  aria-invalid={fault?.field === "almost_gone_pct"}
                  bind:value={draft.almost_gone_pct}
                  {...fieldHandlers(product, "almost_gone_pct")}
                />
                <span class="muted small">{draft.almost_gone_pct === 0 ? "off" : "%"}</span>
              </label>
            {:else}
              <span class="mono"
                >{product.almost_gone_pct ? `${product.almost_gone_pct}%` : "off"}</span
              >
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only"
                  >Default price ({currencySymbol()}) for {product.display_name}</span
                >
                <input
                  type="text"
                  inputmode="decimal"
                  autocomplete="off"
                  placeholder="none"
                  aria-invalid={fault?.field === "default_price"}
                  bind:value={draft.default_price}
                  {...fieldHandlers(product, "default_price")}
                />
              </label>
            {:else if product.default_price_minor === null}
              <span class="muted">—</span>
            {:else}
              <span class="mono">{formatPrice(product.default_price_minor)}</span>
            {/if}
          </td>
          <td>
            {#if product.provisional}
              <span class="badge-hand">{sourceText(product)}</span>
            {:else}
              <span class="from-tag">From tag</span>
            {/if}
          </td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  table {
    min-width: 1520px;
  }

  .name {
    width: 30%;
  }

  .catalog {
    min-width: 200px;
  }

  .named {
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .grow {
    flex: 1;
    display: flex;
  }

  .grow input {
    flex: 1;
  }

  .title {
    font-family: var(--font-head);
    font-weight: 600;
  }

  .inline {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .inline input {
    width: 80px;
    font-family: var(--font-mono);
  }

  .strong {
    font-weight: 700;
  }

  .small {
    font-size: 12px;
  }

  .from-tag {
    font-size: 12px;
    font-weight: 600;
    padding: 3px 9px;
    border-radius: 6px;
    background: var(--chip);
    white-space: nowrap;
  }

  .rowstatus {
    margin: 6px 0 0 42px;
    font-size: 13px;
    min-height: 1lh;
  }
</style>
