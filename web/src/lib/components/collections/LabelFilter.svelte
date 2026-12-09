<script lang="ts">
  /** The Collections page's label filter (#422): the labels chosen, each with a way to take
   * it off, and an input offering the labels on collections the person can see as they
   * type. Collections match when they have every one. */
  import { listCollectionLabels } from "#lib/api/collections.ts";

  let { labels = $bindable() }: { labels: string[] } = $props();

  let typed = $state("");
  let offered = $state<string[]>([]);
  let lookup: AbortController | null = null;

  function lookUp(): void {
    lookup?.abort();
    const controller = new AbortController();
    lookup = controller;
    // Type-ahead only helps: a failed look-up just offers nothing.
    listCollectionLabels(typed.trim(), controller.signal).then(
      (found) => {
        if (!controller.signal.aborted) offered = found;
      },
      () => {
        if (!controller.signal.aborted) offered = [];
      },
    );
  }

  function add(event: SubmitEvent): void {
    event.preventDefault();
    const label = typed.trim();
    if (!label) return;
    if (!labels.some((chosen) => chosen.toLowerCase() === label.toLowerCase()))
      labels = [...labels, label];
    typed = "";
    offered = [];
  }
</script>

<div class="labelfilter">
  <form class="add" onsubmit={add}>
    <input
      aria-label="Filter by label"
      placeholder="Filter by label"
      list="label-filter-options"
      maxlength="40"
      autocomplete="off"
      bind:value={typed}
      oninput={lookUp}
    />
    <datalist id="label-filter-options">
      {#each offered as label (label)}<option value={label}></option>{/each}
    </datalist>
    <button type="submit" class="small" disabled={!typed.trim()}>Filter</button>
  </form>
  {#if labels.length > 0}
    <ul class="labels" aria-label="Label filters">
      {#each labels as label (label)}
        <li class="pill">
          <span>{label}</span>
          <button
            type="button"
            class="remove"
            aria-label="Remove the {label} filter"
            onclick={() => (labels = labels.filter((kept) => kept !== label))}>×</button
          >
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .labelfilter,
  .add {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 8px;
  }

  .labels {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    font-weight: 600;
    padding: 2px 10px;
    border-radius: 999px;
    background: var(--chip);
  }

  .remove {
    border: none;
    background: none;
    padding: 0 2px;
    line-height: 1;
    cursor: pointer;
  }
</style>
