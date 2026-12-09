<script lang="ts">
  /** A collection's labels (#421). Whoever may edit it puts labels on, offered the labels
   * already on collections they can see as they type, and takes them off; a refused label
   * says why and keeps what was typed. */
  import { Action, describeProblems } from "#lib/action.svelte.ts";
  import { type Collection, labelCollection, listCollectionLabels } from "#lib/api/collections.ts";

  interface Props {
    collection: Collection;
    onchanged: (changed: Collection) => void;
  }

  let { collection, onchanged }: Props = $props();

  let typed = $state("");
  let offered = $state<string[]>([]);
  const labelling = new Action(describeProblems);
  let lookup: AbortController | null = null;

  function lookUp(): void {
    lookup?.abort();
    const controller = new AbortController();
    lookup = controller;
    // Type-ahead only helps: a failed look-up just offers nothing.
    listCollectionLabels(typed.trim(), controller.signal).then(
      (found) => {
        if (!controller.signal.aborted) offered = found;
      },
      () => {
        if (!controller.signal.aborted) offered = [];
      },
    );
  }

  function save(labels: string[], then?: () => void): void {
    void labelling.run(async () => {
      onchanged(await labelCollection(collection.id, labels));
      then?.();
    });
  }

  function add(event: SubmitEvent): void {
    event.preventDefault();
    if (!typed.trim()) return;
    save([...collection.labels, typed], () => {
      typed = "";
      offered = [];
    });
  }
</script>

{#if collection.labels.length > 0}
  <ul class="labels" aria-label="Labels">
    {#each collection.labels as label (label)}
      <li class="pill">
        <span>{label}</span>
        {#if collection.can_edit}
          <button
            type="button"
            class="remove"
            aria-label="Take off {label}"
            disabled={labelling.busy}
            onclick={() => save(collection.labels.filter((kept) => kept !== label))}>×</button
          >
        {/if}
      </li>
    {/each}
  </ul>
{/if}
{#if collection.can_edit}
  <form class="add" onsubmit={add}>
    <input
      aria-label="Add a label"
      placeholder="Add a label"
      list="collection-labels"
      maxlength="40"
      autocomplete="off"
      bind:value={typed}
      oninput={lookUp}
    />
    <datalist id="collection-labels">
      {#each offered as label (label)}<option value={label}></option>{/each}
    </datalist>
    <button type="submit" class="small" disabled={labelling.busy || !typed.trim()}>Add label</button
    >
  </form>
{/if}
{#if labelling.failure}<p role="alert" class="error">{labelling.failure}</p>{/if}

<style>
  .labels {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    list-style: none;
    margin: 0;
    padding: 0;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    font-weight: 600;
    padding: 2px 10px;
    border-radius: 999px;
    background: var(--chip);
  }

  .remove {
    border: none;
    background: none;
    padding: 0 2px;
    line-height: 1;
    cursor: pointer;
  }

  .add {
    display: flex;
    flex-wrap: wrap;
    align-items: end;
    gap: 6px 8px;
  }
</style>
