<script lang="ts">
  /** Whose use a print job linked to no request is (#378): its person, with who set it and
   * when, or Unassigned. An Editor or Admin can set, change or clear it; a refused change
   * says why. */
  import { Action, describeProblems } from "#lib/action.svelte.ts";
  import {
    type JobPerson,
    listPeople,
    type PersonChoice,
    setJobPerson,
  } from "#lib/api/print-jobs.ts";
  import { dateTime } from "#lib/format.ts";

  interface Props {
    jobId: number;
    /** The job, for the buttons' labels. */
    jobName: string;
    person: JobPerson | null;
    canSet: boolean;
    /** After the person was saved or cleared. */
    onchanged: () => void;
  }

  let { jobId, jobName, person, canSet, onchanged }: Props = $props();

  // The accounts to choose from while editing; null otherwise.
  let people = $state<PersonChoice[] | null>(null);
  let chosen = $state<number | null>(null);
  const setting = new Action(describeProblems);

  async function start(): Promise<void> {
    chosen = person?.user_id ?? null;
    await setting.run(async () => {
      people = await listPeople();
    });
  }

  async function save(userId: number | null): Promise<void> {
    await setting.run(async () => {
      await setJobPerson(jobId, userId);
      people = null;
      onchanged();
    });
  }

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    if (chosen !== null) void save(chosen);
  }
</script>

<span class="person">
  {#if person}
    <strong>{person.username}</strong>
    <span class="muted set"
      >Set by {person.set_by ?? "a removed account"} · {dateTime(person.set_at)}</span
    >
  {:else}
    <span class="muted">Unassigned</span>
  {/if}
  {#if canSet && people === null}
    <button
      type="button"
      class="link"
      disabled={setting.busy}
      onclick={() => void start()}
      aria-label="{person ? 'Change' : 'Set'} person on {jobName}"
      >{person ? "Change" : "Set person"}</button
    >
  {/if}
</span>
{#if people !== null}
  <form class="choose" onsubmit={submit}>
    <select aria-label="Person" bind:value={chosen} required>
      <option value={null} disabled>Choose a person</option>
      {#each people as choice (choice.id)}
        <option value={choice.id}>{choice.username}</option>
      {/each}
    </select>
    <button type="submit" class="small" disabled={setting.busy || chosen === null}>Save</button>
    {#if person}
      <button type="button" class="small" disabled={setting.busy} onclick={() => void save(null)}
        >Clear</button
      >
    {/if}
    <button type="button" class="small" disabled={setting.busy} onclick={() => (people = null)}
      >Cancel</button
    >
  </form>
{/if}
{#if setting.failure}<p role="alert" class="error">{setting.failure}</p>{/if}

<style>
  .person {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 2px 8px;
    font-size: 13px;
  }

  .set {
    font-size: 12px;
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

  .choose {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 6px 8px;
    margin-top: 6px;
    font-size: 13px;
  }

  .error {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--danger);
  }
</style>
