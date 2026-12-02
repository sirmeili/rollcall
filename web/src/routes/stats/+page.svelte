<script lang="ts">
  import { onMount } from "svelte";
  import { describeError } from "#lib/api/errors.ts";
  import { getStats, type Grouping, type StatsOut } from "#lib/api/stats.ts";
  import UseByPerson from "#lib/components/stats/UseByPerson.svelte";
  import OpenDurations from "#lib/components/stats/OpenDurations.svelte";
  import UseByProduct from "#lib/components/stats/UseByProduct.svelte";
  import {
    barHeights,
    costText,
    GROUPINGS,
    gramsText,
    periodLabel,
    STATS_NOTE,
  } from "#lib/stats.ts";

  let group = $state<Grouping>("month");
  let from = $state("");
  let to = $state("");
  let found = $state<StatsOut | null>(null);
  let failure = $state<string | null>(null);
  let busy = $state(false);

  const heights = $derived(barHeights(found?.periods.map((p) => p.grams_used.grams) ?? []));
  const nothingUsed = $derived(found !== null && found.grams_used.grams === 0);

  /** Load the stats for the range in the fields (the server's default while they are empty). */
  async function load(): Promise<void> {
    busy = true;
    try {
      found = await getStats({ from: from || undefined, to: to || undefined, group });
      from = found.from;
      to = found.to;
      failure = null;
    } catch (error) {
      failure = describeError(error);
    } finally {
      busy = false;
    }
  }

  function regroup(value: Grouping): void {
    group = value;
    void load();
  }

  function show(event: SubmitEvent): void {
    event.preventDefault();
    void load();
  }

  onMount(() => {
    void load();
  });
</script>

<svelte:head><title>Stats · RollCall</title></svelte:head>

<div class="page">
  <div class="pagehead">
    <div>
      <h1>Stats</h1>
      <p>How much filament the household uses, what it costs, and how many spools it empties.</p>
    </div>
  </div>

  <p class="notice" role="note">{STATS_NOTE}</p>

  <form class="toolbar" onsubmit={show}>
    <label class="field">
      <span class="label">From</span>
      <input type="date" bind:value={from} required />
    </label>
    <label class="field">
      <span class="label">To</span>
      <input type="date" bind:value={to} required />
    </label>
    <button type="submit" disabled={busy}>Show</button>
  </form>

  <div class="toolbar chips" role="group" aria-label="Group by">
    {#each GROUPINGS as option (option.value)}
      <button
        type="button"
        class="chip"
        aria-pressed={group === option.value}
        disabled={busy}
        onclick={() => regroup(option.value)}>{option.label}</button
      >
    {/each}
  </div>

  {#if failure}
    <p role="alert" class="error">{failure}</p>
  {/if}

  {#if !found}
    {#if !failure}<p class="muted">Loading…</p>{/if}
  {:else}
    <section class="totals" aria-label="Totals">
      <div class="card total">
        <p class="label">Grams used</p>
        <p class="figure">{gramsText(found.grams_used)}</p>
      </div>
      <div class="card total">
        <p class="label">Filament cost</p>
        <p class="figure">{costText(found.filament_cost)}</p>
      </div>
      <div class="card total">
        <p class="label">Spools emptied</p>
        <p class="figure">{found.spools_emptied}</p>
      </div>
    </section>

    {#if nothingUsed}
      <p class="muted">No filament used in this range.</p>
    {/if}

    <div class="card">
      <div class="chart" role="img" aria-label={`Grams used per ${found.group}`}>
        {#each found.periods as period, index (period.start)}
          <div
            class="bar"
            class:about={period.grams_used.provisional}
            style:height={`${heights[index]}%`}
            title={`${periodLabel(period.start, found.group)}: ${gramsText(period.grams_used)}`}
          ></div>
        {/each}
      </div>
    </div>

    <div class="tablebox">
      <table aria-label={`Grams used and spools emptied per ${found.group}`}>
        <thead>
          <tr>
            <th scope="col">{GROUPINGS.find((g) => g.value === found?.group)?.label}</th>
            <th scope="col">Grams used</th>
            <th scope="col">Filament cost</th>
            <th scope="col">Spools emptied</th>
          </tr>
        </thead>
        <tbody>
          {#each found.periods as period (period.start)}
            <tr>
              <td>{periodLabel(period.start, found.group)}</td>
              <td class="mono">{gramsText(period.grams_used)}</td>
              <td class="mono">{costText(period.filament_cost)}</td>
              <td class="mono">{period.spools_emptied}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    <UseByProduct products={found.by_product} lines={found.by_line} materials={found.by_material} />

    <UseByPerson people={found.by_person} />

    <OpenDurations durations={found.open_durations} openNow={found.open_now} />
  {/if}
</div>

<style>
  .chips {
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .toolbar button[type="submit"] {
    align-self: flex-end;
  }

  .totals {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 12px;
  }

  .total {
    gap: 6px;
  }

  .figure {
    margin: 0;
    font-family: var(--font-mono);
    font-size: 24px;
    font-weight: 600;
  }

  .chart {
    display: flex;
    align-items: flex-end;
    gap: 2px;
    height: 180px;
  }

  .bar {
    flex: 1 1 0;
    min-width: 1px;
    background: var(--accent);
    border-radius: 4px 4px 0 0;
  }

  /* On a spool still open: may change. */
  .bar.about {
    opacity: 0.55;
  }
</style>
