<script lang="ts">
  /** Recent print jobs with their fixes, for the Printer page (#355): link a job to one
   * of the Queued requests, or those waiting on filament; unlink it from its request;
   * correct its result once it has ended. Each fix asks the page to read its data again; a
   * refused one says why. */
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

  let busy = $state(false);
  let failure = $state<string | null>(null);
  // Linking: the job, and the requests it can be linked to.
  let linking = $state<{ job: PrintJobOut; requests: RequestRow[] } | null>(null);

  async function run(change: () => Promise<unknown>): Promise<void> {
    busy = true;
    failure = null;
    try {
      await change();
      await onchanged();
    } catch (error) {
      failure = describeError(error);
    } finally {
      busy = false;
    }
  }

  async function startLinking(job: PrintJobOut): Promise<void> {
    failure = null;
    try {
      linking = { job, requests: await linkableRequests() };
    } catch (error) {
      failure = describeError(error);
    }
  }

  const fixes: Fixes = $derived({
    busy,
    link: (job) => void startLinking(job),
    unlink: (job) => {
      const found = job.request;
      if (found) void run(() => unlinkPrintJob(found.id, found.status, job.id));
    },
    correct: (job, result) => void run(() => correctPrintJob(job.id, result)),
  });
</script>

{#if failure}<p class="error" role="alert">{failure}</p>{/if}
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
