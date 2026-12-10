<script lang="ts">
  import type { ProductSummary } from "#lib/api/types.ts";
  import type { CatalogEntry } from "#lib/catalog-links.ts";
  import CatalogColorCell from "#lib/components/products/CatalogColorCell.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { hexText } from "#lib/format.ts";
  import {
    NAME_FIELD,
    NUMBER_FIELDS,
    numberText,
    priceLabel,
    priceText,
  } from "#lib/product-fields.ts";
  import { fieldHandlers, type RowEditing, statusText } from "#lib/product-saves.svelte.ts";
  import { type Draft, draftFault, onOrderCell, sourceText, spoolCount } from "#lib/products.ts";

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
                  <span class="sr-only">{NAME_FIELD.label} for #{hexText(product.color_rgba)}</span>
                  <input
                    class="title"
                    type="text"
                    maxlength={NAME_FIELD.maxlength}
                    aria-invalid={fault?.field === "display_name"}
                    bind:value={draft.display_name}
                    {...fieldHandlers(editing, product.id, "display_name")}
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
                <span class="sr-only"
                  >{NUMBER_FIELDS.low_stock_threshold.label} for {product.display_name}</span
                >
                <input
                  type="number"
                  {...NUMBER_FIELDS.low_stock_threshold.limits}
                  aria-invalid={fault?.field === "low_stock_threshold"}
                  bind:value={draft.low_stock_threshold}
                  {...fieldHandlers(editing, product.id, "low_stock_threshold")}
                />
                {#if draft.low_stock_threshold === 0}<span class="muted small">off</span>{/if}
              </label>
            {:else}
              <span class="mono">{numberText(product, "low_stock_threshold")}</span>
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only"
                  >{NUMBER_FIELDS.nearly_out_pct.label} for {product.display_name}</span
                >
                <input
                  type="number"
                  {...NUMBER_FIELDS.nearly_out_pct.limits}
                  aria-invalid={fault?.field === "nearly_out_pct"}
                  bind:value={draft.nearly_out_pct}
                  {...fieldHandlers(editing, product.id, "nearly_out_pct")}
                />
                <span class="muted small">%</span>
              </label>
            {:else}
              <span class="mono">{numberText(product, "nearly_out_pct")}</span>
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only"
                  >{NUMBER_FIELDS.almost_gone_pct.label} for {product.display_name}</span
                >
                <input
                  type="number"
                  {...NUMBER_FIELDS.almost_gone_pct.limits}
                  aria-invalid={fault?.field === "almost_gone_pct"}
                  bind:value={draft.almost_gone_pct}
                  {...fieldHandlers(editing, product.id, "almost_gone_pct")}
                />
                <span class="muted small">{draft.almost_gone_pct === 0 ? "off" : "%"}</span>
              </label>
            {:else}
              <span class="mono">{numberText(product, "almost_gone_pct")}</span>
            {/if}
          </td>
          <td>
            {#if draft}
              <label class="inline">
                <span class="sr-only">{priceLabel()} for {product.display_name}</span>
                <input
                  type="text"
                  inputmode="decimal"
                  autocomplete="off"
                  placeholder="none"
                  aria-invalid={fault?.field === "default_price"}
                  bind:value={draft.default_price}
                  {...fieldHandlers(editing, product.id, "default_price")}
                />
              </label>
            {:else}
              <span class={product.default_price_minor === null ? "muted" : "mono"}
                >{priceText(product)}</span
              >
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
