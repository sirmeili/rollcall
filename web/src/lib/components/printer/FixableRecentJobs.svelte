<script lang="ts">
  /** Recent print jobs with their fixes, for the Printer page (#355): link a job to one
   * of the Queued requests, or those waiting on filament; unlink it from its request;
   * correct its result once it has ended. Each fix asks the page to read its data again; a
   * refused one says why. */
  import { Action } from "#lib/action.svelte.ts";
  import { describeError } from "#lib/api/errors.ts";
  import { correctPrintJob, type PrintJobOut } from "#lib/api/print-jobs.ts";
  import { type RequestRow, unlinkPrintJob } from "#lib/api/requests.ts";
  import LinkJobDialog, { linkableRequests } from "#lib/components/printer/LinkJobDialog.svelte";
  import RecentJobs, { type Fixes } from "#lib/components/printer/RecentJobs.svelte";

  interface Props {
    jobs: PrintJobOut[];
    showPrinter: boolean;
    phone: boolean;
    /** Read the page's data again, after a fix. */
    onchanged: () => Promise<void>;
  }

  let { jobs, showPrinter, phone, onchanged }: Props = $props();

  const fixing = new Action();
  // Linking: the job, and the requests it can be linked to.
  let linking = $state<{ job: PrintJobOut; requests: RequestRow[] } | null>(null);

  function run(change: () => Promise<unknown>): void {
    void fixing.run(async () => {
      await change();
      await onchanged();
    });
  }

  async function startLinking(job: PrintJobOut): Promise<void> {
    fixing.failure = null;
    try {
      linking = { job, requests: await linkableRequests() };
    } catch (error) {
      fixing.failure = describeError(error);
    }
  }

  const fixes: Fixes = $derived({
    busy: fixing.busy,
    link: (job) => void startLinking(job),
    unlink: (job) => {
      const found = job.request;
      if (found) run(() => unlinkPrintJob(found.id, found.status, job.id));
    },
    correct: (job, result) => run(() => correctPrintJob(job.id, result)),
  });
</script>

{#if fixing.failure}<p class="error" role="alert">{fixing.failure}</p>{/if}
<RecentJobs {jobs} {showPrinter} {phone} {fixes} oncorrected={onchanged} />

{#if linking}
  <LinkJobDialog
    job={linking.job}
    requests={linking.requests}
    onlinked={onchanged}
    onclose={() => (linking = null)}
  />
{/if}

<style>
  .error {
    margin: 0;
  }
</style>
