<script lang="ts">
  /** "From the model file": what RollCall read from a 3MF. The slicer, each plate with its
   * time and grams and the total when the file is sliced, the model filaments, a project
   * file's parts on each plate (a sliced file's objects), and what couldn't be read. On the
   * request page it is a card of its own, with the choice each model filament is matched to;
   * on the form, part of the model's card. */
  import type { Choice, ModelDetails } from "#lib/api/requests.ts";
  import { matchedNames } from "#lib/requests/matches.ts";
  import {
    estimateText,
    filamentText,
    partsOn,
    slicerText,
    totals,
  } from "#lib/requests/model-details.ts";

  interface Props {
    details: ModelDetails;
    /** A card of its own, under an h2; else a part of the form's card, under an h3. */
    card?: boolean;
    /** The request's choices, to show the one each model filament is matched to. */
    choices?: Choice[];
  }

  let { details, card = false, choices = [] }: Props = $props();

  const id = $props.id();
  const total = $derived(totals(details));
  const chosen = $derived(matchedNames(choices));
</script>

<section class={card ? "card sect" : "inform"} aria-labelledby="{id}-h">
  {#if card}
    <h2 id="{id}-h">From the model file</h2>
  {:else}
    <h3 id="{id}-h">From the model file</h3>
  {/if}
  {#if details.slicer}
    <p class="slicer">Slicer: {slicerText(details.slicer)}</p>
  {/if}
  {#if details.warnings.length}
    <ul class="warnings" aria-label="What the file doesn't say">
      {#each details.warnings as warning (warning)}<li>{warning}</li>{/each}
    </ul>
  {/if}
  {#if details.plates.length}
    <ul class="plates" aria-label="Plates">
      {#each details.plates as plate (plate.number)}
        {@const estimate = estimateText(plate.seconds, plate.grams)}
        {@const parts = partsOn(details, plate.number)}
        <li>
          <span class="plate">Plate {plate.number}{estimate ? ` · ${estimate}` : ""}</span>
          {#if parts.length}
            <ul class="things" aria-label="Parts on plate {plate.number}">
              {#each parts as part, i (i)}
                <li>{part.name} · Filament {part.model_filament}</li>
              {/each}
            </ul>
          {:else if plate.objects.length}
            <span class="things">{plate.objects.join(", ")}</span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  {#if total}
    <p class="total">Total · {estimateText(total.seconds, total.grams)}</p>
  {/if}
  {#if details.model_filaments.length}
    <ul class="filaments" aria-label="Model filaments">
      {#each details.model_filaments as filament (filament.number)}
        <li>
          {#if filament.color}
            <span
              class="swatch"
              role="img"
              aria-label="Filament {filament.number} color #{filament.color}"
              style:background="#{filament.color}"
            ></span>
          {/if}
          {filamentText(filament)}
          {#if chosen.has(filament.number)}
            · <span class="chosen">Chosen: {chosen.get(filament.number)}</span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .inform {
    margin-top: 14px;
    padding-top: 12px;
    border-top: 1px solid var(--line);
  }

  h3 {
    font-size: 15px;
    margin: 0 0 8px;
  }

  .slicer,
  .total {
    margin: 0 0 8px;
  }

  .total {
    font-weight: 600;
  }

  ul {
    list-style: none;
    margin: 0 0 10px;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .warnings li {
    color: var(--muted);
    font-size: 13px;
  }

  .plate {
    font-weight: 600;
  }

  .things {
    display: block;
    margin: 2px 0 0;
    color: var(--muted);
    font-size: 13px;
    gap: 2px;
  }

  .filaments li {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .chosen {
    font-weight: 600;
  }

  .swatch {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 1px solid var(--line);
    flex: none;
  }
</style>
