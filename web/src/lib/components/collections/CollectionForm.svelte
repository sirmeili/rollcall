<script lang="ts">
  /** A collection's name and description, for a new collection or an edit. A refused save
   * says why. */
  import { Action, describeProblems } from "#lib/action.svelte.ts";
  import type { CollectionBody } from "#lib/api/collections.ts";

  /** The server's limits (COLLECTION_NAME_MAX and COLLECTION_DESCRIPTION_MAX). */
  const NAME_MAX = 100;
  const DESCRIPTION_MAX = 2000;

  interface Props {
    initial?: CollectionBody;
    /** The save button's label. */
    submitLabel: string;
    onsave: (body: CollectionBody) => Promise<unknown>;
    oncancel: () => void;
  }

  let { initial = { name: "", description: "" }, submitLabel, onsave, oncancel }: Props = $props();

  // Copied once: the form edits its own values.
  // svelte-ignore state_referenced_locally
  let name = $state(initial.name);
  // svelte-ignore state_referenced_locally
  let description = $state(initial.description);
  const saving = new Action(describeProblems);

  function submit(event: SubmitEvent): void {
    event.preventDefault();
    void saving.run(() => onsave({ name, description }));
  }
</script>

<form class="card collection-form" onsubmit={submit}>
  <label class="field">
    <span class="label">Name</span>
    <input type="text" bind:value={name} maxlength={NAME_MAX} required />
  </label>
  <label class="field">
    <span class="label">Description <span class="muted">(optional)</span></span>
    <textarea bind:value={description} maxlength={DESCRIPTION_MAX} rows="3"></textarea>
  </label>
  {#if saving.failure}<p role="alert" class="error">{saving.failure}</p>{/if}
  <div class="actions">
    <button type="submit" class="primary" disabled={saving.busy}>{submitLabel}</button>
    <button type="button" disabled={saving.busy} onclick={oncancel}>Cancel</button>
  </div>
</form>

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  textarea {
    padding: 10px 12px;
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
