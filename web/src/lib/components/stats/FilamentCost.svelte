<script lang="ts">
  /** A filament cost outside the Stats page (#385), such as a print request's or a print
   * job's: "Filament cost about $2.20", with an info hint that opens the Stats page's note
   * on estimates and prices. */
  import type { FilamentCost } from "#lib/api/stats.ts";
  import { costText, STATS_NOTE } from "#lib/stats.ts";

  interface Props {
    cost: FilamentCost;
    label?: string;
  }

  let { cost, label = "Filament cost" }: Props = $props();

  let open = $state(false);
</script>

<span class="fcost">
  <span class="label">{label}</span>
  <span class="value">{costText(cost)}</span>
  <button
    type="button"
    class="info"
    aria-label="About this cost"
    aria-expanded={open}
    title={STATS_NOTE}
    onclick={() => (open = !open)}>i</button
  >
  {#if open}<span class="note" role="note">{STATS_NOTE}</span>{/if}
</span>

<style>
  .fcost {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    font-size: 13px;
  }

  .label {
    color: var(--muted);
  }

  .value {
    font-family: var(--font-mono);
  }

  .info {
    width: 20px;
    height: 20px;
    min-height: 0;
    padding: 0;
    border-radius: 50%;
    border: 1px solid var(--line);
    background: transparent;
    color: var(--muted);
    font-size: 12px;
    font-weight: 700;
    font-style: italic;
    line-height: 1;
  }

  .note {
    flex-basis: 100%;
    color: var(--muted);
  }
</style>
