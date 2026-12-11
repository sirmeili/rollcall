<script lang="ts">
  import type { Snapshot } from "@sveltejs/kit";
  import { describeError } from "#lib/api/errors.ts";
  import { getInventory, listSpools, moveSpools } from "#lib/api/stock.ts";
  import type { Page, ProductSummary, SpoolRow, SpoolState } from "#lib/api/types.ts";
  import { session } from "#lib/auth/session.svelte.ts";
  import MoveBar from "#lib/components/spools/MoveBar.svelte";
  import PhoneControls from "#lib/components/spools/PhoneControls.svelte";
  import SpoolFilterSheet from "#lib/components/spools/SpoolFilterSheet.svelte";
  import SpoolList from "#lib/components/spools/SpoolList.svelte";
  import SpoolTable from "#lib/components/spools/SpoolTable.svelte";
  import { page } from "$app/state";
  import { ALL_TYPES, filamentTypes } from "#lib/inventory.ts";
  import { NEW_SPOOL_PATH } from "#lib/nav.ts";
  import { notOnReload } from "#lib/snapshots.ts";
  import {
    countText,
    knownLocations,
    noFilter,
    PAGE_SIZE,
    rangeText,
    type SpoolFilter,
    STATE_FILTERS,
  } from "#lib/spools.ts";
  import { viewport } from "#lib/viewport.svelte.ts";

  /** Wait this long after the last keystroke before searching. */
  const SEARCH_DELAY_MS = 250;

  let inventory = $state<ProductSummary[]>([]);
  let result = $state<Page<SpoolRow> | null>(null);
  let failure = $state<string | null>(null);
  let notice = $state<string | null>(null);

  let stateFilter = $state<SpoolState | "all">("all");
  let type = $state(ALL_TYPES);
  // Inventory's "View spools" opens this page searched for the product (?q=).
  let search = $state(page.url?.searchParams.get("q") ?? "");
  let offset = $state(0);
  let reloads = $state(0);

  /** The filters and search Back and Forward bring back; a reload starts without them. Paging,
   * the selection and the sheet are left out. */
  interface SpoolFilterAndSearch extends SpoolFilter {
    search: string;
  }

  export const snapshot: Snapshot<SpoolFilterAndSearch> = notOnReload({
    capture: () => ({ state: stateFilter, type, search }),
    restore: (left) =>
      filter(() => {
        // A restored search was typed before leaving: list it without the search delay. Only a
        // change reruns the load, which clears this; with none it would hold for the next key.
        restoring =
          left.state !== stateFilter || left.type !== type || left.search !== search || offset > 0;
        stateFilter = left.state;
        type = left.type;
        search = left.search;
      }),
  });
  /** Set by `restore`: the next load goes at once. Not state, so the load does not rerun on it. */
  let restoring = false;

  let selected = $state(new Set<number>());
  let moving = $state(false);
  let sheetOpen = $state(false);

  const canEdit = $derived(session.can("editor"));
  const screen = viewport();
  const spools = $derived(result?.items ?? []);

  async function loadCounts(): Promise<void> {
    try {
      inventory = await getInventory();
    } catch {
      // The counts and the type list are extras; the table still works without them.
    }
  }

  $effect(() => {
    void loadCounts();
  });

  /** The query for a set of filters and the current search. */
  function queryFor(state: SpoolState | "all", chosen: string) {
    return {
      states: state === "all" ? [] : [state],
      type: chosen === ALL_TYPES ? undefined : chosen,
      q: search,
    };
  }

  /** How many spools match a filter, for the sheet's Show button. */
  async function countMatching(next: SpoolFilter, signal: AbortSignal): Promise<number> {
    const found = await listSpools(
      { ...queryFor(next.state, next.type), limit: 1, offset: 0 },
      signal,
    );
    return found.total;
  }

  function applySheet(next: SpoolFilter): void {
    sheetOpen = false;
    filter(() => {
      stateFilter = next.state;
      type = next.type;
    });
  }

  function clearFilters(): void {
    applySheet(noFilter());
  }

  // Reload whenever a filter, the page or `reloads` changes; typing waits for a pause.
  $effect(() => {
    const query = { ...queryFor(stateFilter, type), limit: PAGE_SIZE, offset };
    void reloads;
    const controller = new AbortController();
    async function load(): Promise<void> {
      try {
        const found = await listSpools(query, controller.signal);
        // An answer for filters since replaced (by typing, or by a restore) is dropped.
        if (controller.signal.aborted) return;
        result = found;
        failure = null;
      } catch (error) {
        if (!controller.signal.aborted) failure = describeError(error);
      }
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    if (restoring) {
      restoring = false;
      void load();
    } else {
      timer = setTimeout(load, SEARCH_DELAY_MS);
    }
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  });

  function filter(apply: () => void): void {
    apply();
    offset = 0;
    selected = new Set();
  }

  function toggle(id: number): void {
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    selected = next;
  }

  async function move(location: string | null): Promise<void> {
    moving = true;
    notice = null;
    try {
      const moved = await moveSpools([...selected], location);
      notice = location
        ? `Moved ${moved.length} to ${location}.`
        : `Cleared the location of ${moved.length}.`;
      selected = new Set();
      reloads += 1;
    } catch (error) {
      notice = describeError(error);
    } finally {
      moving = false;
    }
  }
</script>

<svelte:head><title>Spools · RollCall</title></svelte:head>

<!-- On a phone the Move bar is pinned over the end of the page, so the page leaves room. -->
<div class="page" class:moving={screen.phone && canEdit && selected.size > 0}>
  <div class="pagehead">
    <div>
      <h1>Spools</h1>
      {#if inventory.length}<p>{countText(inventory)}</p>{/if}
    </div>
    <!-- On a phone, Add spool is in the bottom bar instead. -->
    {#if canEdit && !screen.phone}
      <a class="button primary" href={NEW_SPOOL_PATH}>
        <svg
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2.4"
          aria-hidden="true"
        >
          <path d="M12 5v14M5 12h14"></path>
        </svg>
        Add spool by hand
      </a>
    {/if}
  </div>

  {#if screen.phone}
    <PhoneControls
      {search}
      filter={{ state: stateFilter, type }}
      onsearch={(text) => filter(() => (search = text))}
      onopen={() => (sheetOpen = true)}
      onclear={clearFilters}
    />
  {:else}
    <div class="toolbar">
      <label class="search">
        <span class="sr-only">Search spools</span>
        <svg
          width="18"
          height="18"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          aria-hidden="true"
        >
          <circle cx="11" cy="11" r="7"></circle>
          <path d="m20 20-3.5-3.5"></path>
        </svg>
        <input
          type="search"
          placeholder="Product, type, location or notes"
          maxlength="100"
          value={search}
          oninput={(event) => filter(() => (search = event.currentTarget.value))}
        />
      </label>
      <div class="toolbar chips" role="group" aria-label="Filter by state">
        {#each STATE_FILTERS as option (option.value)}
          <button
            type="button"
            class="chip"
            aria-pressed={stateFilter === option.value}
            onclick={() => filter(() => (stateFilter = option.value))}>{option.label}</button
          >
        {/each}
      </div>
      <label class="type">
        Type
        <select value={type} onchange={(event) => filter(() => (type = event.currentTarget.value))}>
          {#each filamentTypes(inventory) as option (option)}
            <option value={option}>{option}</option>
          {/each}
        </select>
      </label>
    </div>
  {/if}

  {#if notice}<p role="status" class="muted">{notice}</p>{/if}

  {#if canEdit && selected.size > 0}
    <MoveBar
      count={selected.size}
      locations={knownLocations(spools)}
      busy={moving}
      pinned={screen.phone}
      onmove={move}
      onclear={() => (selected = new Set())}
    />
  {/if}

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {:else if !result}
    <p class="muted">Loading…</p>
  {:else}
    {#if screen.phone}
      <SpoolList {spools} selected={canEdit ? selected : null} ontoggle={toggle} />
    {:else}
      <SpoolTable {spools} selected={canEdit ? selected : null} ontoggle={toggle} />
    {/if}
    <div class="pager" class:phone={screen.phone}>
      <span>{rangeText(result.offset, spools.length, result.total)}</span>
      <div class="toolbar">
        <button
          type="button"
          disabled={offset === 0}
          onclick={() => (offset = Math.max(0, offset - PAGE_SIZE))}>Previous</button
        >
        <button
          type="button"
          disabled={offset + PAGE_SIZE >= result.total}
          onclick={() => (offset += PAGE_SIZE)}>Next</button
        >
      </div>
    </div>
  {/if}
</div>

{#if sheetOpen}
  <SpoolFilterSheet
    filter={{ state: stateFilter, type }}
    types={filamentTypes(inventory)}
    count={countMatching}
    onapply={applySheet}
    onclose={() => (sheetOpen = false)}
  />
{/if}

<style>
  .search {
    position: relative;
    flex: 1 1 260px;
    display: flex;
  }

  .search svg {
    position: absolute;
    left: 14px;
    top: 13px;
    color: var(--muted);
  }

  .search input {
    flex: 1;
    padding-left: 42px;
    background: var(--surface);
  }

  .chips {
    gap: 8px;
  }

  .type {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    font-weight: 600;
    color: var(--muted);
  }

  .type select {
    min-width: 110px;
    background: var(--surface);
  }

  .pager {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 12px;
    color: var(--muted);
    font-size: 14px;
  }

  .pager .toolbar {
    gap: 8px;
  }

  /* On a phone: the range above two even buttons. */
  .pager.phone {
    flex-direction: column;
    align-items: stretch;
    gap: 8px;
  }

  .pager.phone .toolbar {
    display: grid;
    grid-template-columns: 1fr 1fr;
  }

  .moving {
    padding-bottom: 140px;
  }
</style>
