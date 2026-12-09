<script lang="ts">
  /** The print jobs put in a collection directly, such as test prints (#419), newest first:
   * each with its printer, name, date, result and grams used ("about" while its spool isn't
   * Empty). */
  import type { CollectedJob } from "#lib/api/collections.ts";
  import { dateTime } from "#lib/format.ts";
  import { resultLabel } from "#lib/print-jobs.ts";
  import { gramsText } from "#lib/stats.ts";

  interface Props {
    jobs: CollectedJob[];
  }

  let { jobs }: Props = $props();
</script>

<h2>Print jobs</h2>
{#if jobs.length === 0}
  <p class="muted none">No print jobs put in directly.</p>
{:else}
  <div class="tablebox">
    <table aria-label="Print jobs">
      <thead>
        <tr>
          <th>When</th>
          <th>Printer</th>
          <th>Name</th>
          <th>Result</th>
          <th>Grams used</th>
        </tr>
      </thead>
      <tbody>
        {#each jobs as job (job.id)}
          <tr>
            <td class="mono when">{dateTime(job.started_at)}</td>
            <td>{job.printer_name}</td>
            <td>{job.name ?? "Unnamed print job"}</td>
            <td>{resultLabel(job)}</td>
            <td>{job.grams_used ? gramsText(job.grams_used) : "—"}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  </div>
{/if}

<style>
  h2 {
    margin: 0 0 10px;
    font-size: 16px;
  }

  .none {
    margin: 0;
  }

  .when {
    font-size: 13px;
    white-space: nowrap;
  }
</style>
