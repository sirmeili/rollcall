<script lang="ts">
  /** What an ended print job used on one spool: the grams that count with their source,
   * and the AMS figure and estimate beside them. An Editor or Admin can correct the grams;
   * a refused correction says why. */
  import { describeError } from "#lib/api/errors.ts";
  import { correctUsage, type SlotUsage } from "#lib/api/job-usage.ts";
  import { problemsOf } from "#lib/api/requests.ts";
  import { besideTexts, sourceText, USAGE_MAX_G, usedText } from "#lib/job-usage.ts";

  interface Props {
    jobId: number;
    usage: SlotUsage;
    /** The spool, for the correction's label. */
    spoolName: string;
    canCorrect: boolean;
    /** After a correction is saved. */
    oncorrected: () => void;
  }

  let { jobId, usage, spoolName, canCorrect, oncorrected }: Props = $props();

  let editing = $state(false);
  let grams = $state<number | null>(null);
  let busy = $state(false);
  let failure = $state<string | null>(null);

  function start(): void {
    grams = usage.used_g;
    failure = null;
    editing = true;
  }

  async function save(event: SubmitEvent): Promise<void> {
    event.preventDefault();
    if (grams === null) return;
    busy = true;
    failure = null;
    try {
      await correctUsage(jobId, usage.spool_id, grams);
      editing = false;
      oncorrected();
    } catch (error) {
      const problems = problemsOf(error);
      failure = problems ? Object.values(problems).join(" ") : describeError(error);
    } finally {
      busy = false;
    }
  }
</script>

<span class="usage">
  <strong class="used">{usedText(usage)}</strong>
  <span class="source {usage.source}">{sourceText(usage)}</span>
  {#each besideTexts(usage) as text (text)}<span class="beside">{text}</span>{/each}
  {#if canCorrect && !editing}
    <button type="button" class="link" onclick={start} aria-label="Correct grams on {spoolName}"
      >Correct</button
    >
  {/if}
</span>
{#if editing}
  <form class="correct" onsubmit={save}>
    <label
      >Grams used on {spoolName}
      <input type="number" min="0" max={USAGE_MAX_G} step="1" required bind:value={grams} /></label
    >
    <button type="submit" class="small" disabled={busy || grams === null}>Save</button>
    <button type="button" class="small" disabled={busy} onclick={() => (editing = false)}
      >Cancel</button
    >
  </form>
{/if}
{#if failure}<p role="alert" class="error">{failure}</p>{/if}

<style>
  .usage {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 8px;
    font-size: 13px;
  }

  .used {
    font-family: var(--font-mono);
  }

  .source {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }

  .source.unknown {
    font-style: italic;
  }

  .beside {
    font-family: var(--font-mono);
    color: var(--muted);
  }

  .link {
    background: none;
    border: none;
    padding: 0;
    color: var(--accent);
    text-decoration: underline;
    cursor: pointer;
    font-size: 13px;
  }

  .correct {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 6px 8px;
    margin-top: 6px;
    font-size: 13px;
  }

  .correct input {
    width: 7em;
  }

  .error {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
</style>
