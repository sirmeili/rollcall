<script lang="ts">
  /** The fixes a print job offers an Editor or Admin (#355), on the Printer page's Recent
   * print jobs and a request's Print jobs: link it to a request or unlink it, and, once it
   * has ended, correct its result (finished ↔ failed) or settle an end not seen. Each is
   * offered only when its handler is given. */
  import type { CorrectedResult, PrintJobResult } from "#lib/api/print-jobs.ts";

  interface Props {
    /** Null while it runs: there is no result to correct yet. */
    result: PrintJobResult | null;
    busy: boolean;
    onlink?: () => void;
    onunlink?: () => void;
    oncorrect?: (result: CorrectedResult) => void;
  }

  let { result, busy, onlink, onunlink, oncorrect }: Props = $props();
</script>

<span class="fixes">
  {#if onlink}
    <button type="button" class="small" disabled={busy} onclick={onlink}>Link to a request</button>
  {/if}
  {#if onunlink}
    <button type="button" class="small" disabled={busy} onclick={onunlink}>Unlink</button>
  {/if}
  {#if oncorrect && result !== null}
    {#if result !== "finished"}
      <button type="button" class="small" disabled={busy} onclick={() => oncorrect("finished")}
        >Mark finished</button
      >
    {/if}
    {#if result !== "failed"}
      <button type="button" class="small" disabled={busy} onclick={() => oncorrect("failed")}
        >Mark failed</button
      >
    {/if}
  {/if}
</span>

<style>
  .fixes {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .fixes:empty {
    display: none;
  }
</style>
