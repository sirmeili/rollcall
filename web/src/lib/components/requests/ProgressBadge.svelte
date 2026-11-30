<script lang="ts">
  /** "2 of 6 printed · 1 failed": the current attempt's print jobs, while it has one. */
  import type { Progress } from "#lib/api/requests.ts";
  import { progressText } from "#lib/requests/labels.ts";

  let { progress }: { progress: Progress | null } = $props();

  const text = $derived(progressText(progress));
</script>

{#if text}
  <span class="printed"
    >{text.printed}{#if text.failed}<span class="failed">&nbsp;{text.failed}</span>{/if}</span
  >
{/if}

<style>
  .printed {
    display: inline-flex;
    align-items: center;
    font-family: var(--font-mono);
    font-size: 13px;
    font-weight: 700;
    padding: 3px 9px;
    border-radius: 6px;
    border: 1px solid var(--line);
    background: var(--surface);
    white-space: nowrap;
  }

  .failed {
    color: var(--danger);
  }
</style>
