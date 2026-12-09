<script lang="ts">
  /** A type-ahead picker of a collection to put a request in (#417): typing narrows the
   * collections offered, most recently active first, matched anywhere in the name without
   * regard to case. The chosen one can be removed again. */
  import type { CollectionRow } from "#lib/api/collections.ts";
  import type { CollectionChoice } from "#lib/requests/form.ts";

  interface Props {
    value: CollectionChoice | null;
    /** The collections offered, in order. */
    choices: CollectionRow[];
    /** Show each collection's owner: for Editors and Admins, who see everyone's. */
    showOwner?: boolean;
    id?: string;
  }

  let { value = $bindable(), choices, showOwner = false, id = "req-collection" }: Props = $props();

  let query = $state("");
  let open = $state(false);
  const matches = $derived(
    choices.filter((row) => row.name.toLowerCase().includes(query.trim().toLowerCase())),
  );

  function choose(row: CollectionRow): void {
    value = { id: row.id, name: row.name };
    query = "";
    open = false;
  }
</script>

<div class="picker">
  {#if value}
    <p class="chosen">
      <strong>{value.name}</strong>
      <button
        type="button"
        class="small"
        aria-label="Remove {value.name}"
        onclick={() => (value = null)}>Remove</button
      >
    </p>
  {/if}
  <label for={id}>{value ? "Move to another collection" : "Find a collection"}</label>
  <input
    {id}
    type="text"
    role="combobox"
    aria-autocomplete="list"
    autocomplete="off"
    placeholder="Type a name"
    aria-controls="{id}-matches"
    aria-expanded={open}
    bind:value={query}
    onfocus={() => (open = true)}
    oninput={() => (open = true)}
    onkeydown={(event) => {
      if (event.key === "Escape") open = false;
    }}
  />
  {#if open}
    <ul id="{id}-matches" class="matches" aria-label="Matching collections">
      {#each matches as row (row.id)}
        <li>
          <button type="button" class="match" onclick={() => choose(row)}>
            {showOwner ? `${row.name} · ${row.owner?.username ?? "No owner"}` : row.name}
          </button>
        </li>
      {:else}
        <li class="muted">No collection matches.</li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  label {
    font-weight: 600;
    font-size: 14px;
  }

  .chosen {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .matches {
    list-style: none;
    margin: 0;
    padding: 4px;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--surface);
    max-height: 240px;
    overflow-y: auto;
  }

  .matches li.muted {
    padding: 8px 10px;
  }

  .match {
    width: 100%;
    text-align: left;
    border: 0;
    background: none;
    padding: 8px 10px;
    border-radius: 8px;
  }

  .match:hover,
  .match:focus-visible {
    background: var(--chip);
  }
</style>
