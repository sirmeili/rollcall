<script lang="ts">
  /** One row for each of the model file's model filaments, labelled with its swatch, type
   * and grams. A row shows the choice assigned to it, or offers the in-stock products closest
   * to its color, the form's other choices, and any product or catalog color from the search.
   * Nothing is chosen for a row until the Requester chooses it. */
  import HexRing from "#lib/components/catalog/HexRing.svelte";
  import ModelFilamentSwatch from "#lib/components/requests/ModelFilamentSwatch.svelte";
  import type { ModelFilament } from "#lib/api/requests.ts";
  import { NOTE_MAX } from "#lib/requests/form.ts";
  import { assignmentOf, chooseFor, suggested, unassigned } from "#lib/requests/assignments.ts";
  import { filamentName, filamentText } from "#lib/requests/model-details.ts";
  import {
    chosenSub,
    type Chosen,
    type FilamentOption,
    type PickerOptions,
  } from "#lib/requests/picker.ts";
  import "#lib/requests/requests.css";

  interface Props {
    filaments: ModelFilament[];
    choices: Chosen[];
    options: PickerOptions;
    /** The form can take no more choices. */
    full: boolean;
    /** The row whose filament the search is choosing, if any. */
    target: number | null;
    /** Choose a row's filament from the search. */
    onsearch: (number: number) => void;
    /** Says what changed, for screen readers. */
    onsay: (said: string) => void;
  }

  let {
    filaments,
    choices = $bindable(),
    options,
    full,
    target,
    onsearch,
    onsay,
  }: Props = $props();

  const spare = $derived(unassigned(choices));

  function use(option: FilamentOption, number: number): void {
    const chosen = chooseFor(choices, option, number);
    choices = chosen.choices;
    onsay(chosen.said);
  }

  function assign(at: number, number: number): void {
    choices = choices.map((choice, i) =>
      i === at ? { ...choice, modelFilament: number } : choice,
    );
    onsay(`Chose ${choices[at].name} for ${filamentName(number)}.`);
  }

  function clear(at: number, number: number): void {
    choices = choices.map((choice, i) => (i === at ? { ...choice, modelFilament: null } : choice));
    onsay(
      `${filamentName(number)} has no choice now. ${choices[at].name} is kept as another choice.`,
    );
  }
</script>

{#snippet offer(label: string, option: FilamentOption, onclick: () => void)}
  <li>
    <button type="button" class="offer" aria-label={label} disabled={full} {onclick}>
      <HexRing hexes={option.hexes} />
      <span class="cinfo">
        <span class="cname">{option.name}</span>
        <span class="csub">{chosenSub(option, 2)}</span>
      </span>
      <span class="use">Use</span>
    </button>
  </li>
{/snippet}

<ol class="mfrows" aria-label="The model's filaments">
  {#each filaments as filament (filament.number)}
    {@const found = assignmentOf(choices, filament.number)}
    {@const name = filamentName(filament.number)}
    <li class="mfrow" class:targeted={target === filament.number}>
      <span class="mfhead">
        <ModelFilamentSwatch {filament} />
        <span class="mflabel">{filamentText(filament)}</span>
      </span>
      {#if found}
        <div class="assigned">
          <HexRing hexes={found.choice.hexes} />
          <span class="cinfo">
            <span class="cname"><span class="sr-only">{name}:</span> {found.choice.name}</span>
            <span class="csub">{chosenSub(found.choice)}</span>
          </span>
          <input
            type="text"
            maxlength={NOTE_MAX}
            placeholder="Note, like main body"
            aria-label="Note for {found.choice.name} ({name})"
            bind:value={choices[found.at].note}
          />
          <button
            type="button"
            class="clear"
            aria-label="Clear the choice for {name}"
            onclick={() => clear(found.at, filament.number)}>Change</button
          >
        </div>
      {:else}
        {@const offers = suggested(filament, options)}
        {#if offers.length}
          <p class="rgroup">Similar in stock</p>
          <ul class="offers">
            {#each offers as option (option.key)}
              {@render offer(`Use ${option.name} for ${name}`, option, () =>
                use(option, filament.number),
              )}
            {/each}
          </ul>
        {/if}
        {#if spare.length}
          <p class="rgroup">Your other choices</p>
          <ul class="offers">
            {#each spare as { choice, at } (`${choice.key}:${at}`)}
              {@render offer(`Use your ${choice.name} choice for ${name}`, choice, () =>
                assign(at, filament.number),
              )}
            {/each}
          </ul>
        {/if}
        <button
          type="button"
          class="search"
          disabled={full}
          aria-pressed={target === filament.number}
          onclick={() => onsearch(filament.number)}>Search for {name}'s filament</button
        >
      {/if}
    </li>
  {/each}
</ol>

<style>
  .mfrows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .mfrow {
    border: 1px solid var(--line);
    border-radius: 12px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .mfrow.targeted {
    border-color: var(--accent);
  }

  .mfhead {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
  }

  .assigned {
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) 220px auto;
    gap: 12px;
    align-items: center;
  }

  .assigned input {
    min-height: 40px;
    font-size: 14px;
  }

  .rgroup {
    margin: 0;
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }

  .offers {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .offer {
    width: 100%;
    display: grid;
    grid-template-columns: 30px minmax(0, 1fr) auto;
    gap: 12px;
    align-items: center;
    justify-items: start;
    text-align: left;
    font-weight: 400;
    min-height: 48px;
  }

  .use {
    justify-self: end;
    font-weight: 600;
    color: var(--accent);
  }

  .search {
    align-self: flex-start;
  }

  @media (max-width: 600px) {
    .assigned {
      grid-template-columns: 30px minmax(0, 1fr);
    }
  }
</style>
