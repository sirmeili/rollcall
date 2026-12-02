<script lang="ts">
  /** A request's print jobs per attempt, the current attempt first, each newest first:
   * name, result (marked when a person corrected it), printer and when it ran, and once it
   * ended, the grams it used on each spool (not shown to a Requester), which an Editor or
   * Admin can correct, and its filament cost. Attempts
   * are titled only when there are several. `actions` adds a job's fixes (#355). */
  import type { Snippet } from "svelte";
  import type { AttemptJobs, RequestJob } from "#lib/api/requests.ts";
  import JobUsage from "#lib/components/printer/JobUsage.svelte";
  import FilamentCost from "#lib/components/stats/FilamentCost.svelte";
  import Ring from "#lib/components/ui/Ring.svelte";
  import { dateTime } from "#lib/format.ts";
  import { resultClass, resultLabel } from "#lib/print-jobs.ts";

  interface Props {
    attempts: AttemptJobs[];
    actions?: Snippet<[RequestJob, number]>;
    canCorrect?: boolean;
    /** After a job's grams were corrected. */
    oncorrected?: () => void;
  }

  let { attempts, actions, canCorrect = false, oncorrected = () => {} }: Props = $props();
</script>

{#each attempts as attempt (attempt.attempt)}
  {#if attempts.length > 1}<p class="attempt">Attempt {attempt.attempt}</p>{/if}
  {#if attempt.jobs.length}
    <ul class="pjobs" aria-label="Attempt {attempt.attempt} print jobs">
      {#each attempt.jobs as job (job.id)}
        <li>
          <span class="pjname">{job.name ?? "Unnamed print job"}</span>
          <span class="result {resultClass(job)}">{resultLabel(job)}</span>
          {#if job.result_corrected}<span class="corrected">Corrected</span>{/if}
          <span class="pjmeta"
            >{job.printer_name} ·
            <span class="mono"
              >{dateTime(job.started_at)} –{#if job.ended_at}&nbsp;{dateTime(
                  job.ended_at,
                )}{/if}</span
            ></span
          >
          {#if job.filament_cost}<span class="pjcost"
              ><FilamentCost cost={job.filament_cost} /></span
            >{/if}
          {#if actions}<span class="pjfix">{@render actions(job, attempt.attempt)}</span>{/if}
          {#if job.ended_at && job.usage?.length}
            <ul class="pjusage" aria-label="Grams used">
              {#each job.usage as used (used.spool_id)}
                <li>
                  <Ring rgba={used.color_rgba} size="sm" />
                  <span>{used.product_name}</span>
                  <JobUsage
                    jobId={job.id}
                    usage={used}
                    spoolName={used.product_name}
                    {canCorrect}
                    {oncorrected}
                  />
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
  {:else}
    <p class="hint">No print jobs yet.</p>
  {/if}
{/each}

<style>
  .attempt {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .pjobs {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }

  .pjobs li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 4px 12px;
    padding: 10px 0;
    align-items: center;
  }

  .pjobs li + li {
    border-top: 1px solid var(--line);
  }

  .pjname {
    font-family: var(--font-head);
    font-weight: 600;
    font-size: 15px;
    overflow-wrap: anywhere;
  }

  .corrected {
    grid-column: 2;
    justify-self: end;
    font-size: 12px;
    color: var(--muted);
  }

  .pjfix,
  .pjcost {
    grid-column: 1 / -1;
  }

  .pjmeta {
    grid-column: 1 / -1;
    font-size: 13px;
    color: var(--muted);
  }

  .mono {
    font-family: var(--font-mono);
  }

  .pjusage {
    grid-column: 1 / -1;
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .pjusage li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 8px;
    font-size: 13px;
  }

  .result {
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 3px 8px;
    border-radius: 6px;
    white-space: nowrap;
  }

  .result.finished {
    background: var(--okbg);
    color: var(--oktext);
  }

  .result.failed {
    background: var(--lowbg);
    color: var(--danger);
  }

  .result.end_not_seen {
    border: 1px dashed var(--muted);
    color: var(--muted);
  }

  .result.running {
    background: var(--text);
    color: var(--bg);
  }

  .hint {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }
</style>
