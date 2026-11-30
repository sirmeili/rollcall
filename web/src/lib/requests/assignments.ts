/** Assigning the form's filament choices to the model file's model filaments. Each model
 * filament has exactly one choice assigned to it, and a choice is assigned to at most one;
 * the server checks the same (server/src/rollcall/print_requests/choices.py). */

import type { SimilarColor } from "#lib/api/catalog.ts";
import type { Choice, ModelFilament } from "#lib/api/requests.ts";
import { stockText } from "#lib/catalog.ts";
import type { FileState } from "#lib/requests/form.ts";
import { filamentName } from "#lib/requests/model-details.ts";
import {
  productKey,
  productOption,
  type Chosen,
  type FilamentOption,
  type PickerOptions,
} from "#lib/requests/picker.ts";

export const UNASSIGNED = "Choose a filament for each of the model's filaments.";

/** A choice on the form, and its place in the list. */
export interface Placed {
  choice: Chosen;
  at: number;
}

/** The choice assigned to a model filament, with its place in the list; null for none. */
export function assignmentOf(choices: Chosen[], number: number): Placed | null {
  const at = choices.findIndex((choice) => choice.modelFilament === number);
  return at < 0 ? null : { choice: choices[at], at };
}

/** The choices assigned to no model filament, each with its place in the list. */
export function unassigned(choices: Chosen[]): Placed[] {
  return choices
    .map((choice, at) => ({ choice, at }))
    .filter(({ choice }) => choice.modelFilament === null);
}

/** Every model filament has a choice. */
export function allAssigned(filaments: ModelFilament[], choices: Chosen[]): boolean {
  return filaments.every((filament) => assignmentOf(choices, filament.number) !== null);
}

/** The choices with `option` added, assigned to model filament `number` (null: none), and
 * what to tell screen readers. */
export function chooseFor(
  choices: Chosen[],
  option: FilamentOption,
  number: number | null,
): { choices: Chosen[]; said: string } {
  return {
    choices: [...choices, { ...option, note: "", modelFilament: number }],
    said:
      number === null
        ? `Added ${option.name}.`
        : `Chose ${option.name} for ${filamentName(number)}.`,
  };
}

/** The choices with no assignment left, each kept as it was. */
export function clearAssignments(choices: Chosen[]): Chosen[] {
  return choices.map((choice) => ({ ...choice, modelFilament: null }));
}

/** Which file the form has, to tell when it is replaced or removed: null while one is
 * uploading or has failed, which changes nothing until it settles. */
export function fileKey(file: FileState): string | null {
  if (file.status === "kept") return "kept";
  if (file.status === "uploaded") return `upload:${file.upload.id}`;
  if (file.status === "none") return "none";
  return null;
}

function similarOption(found: SimilarColor): FilamentOption {
  return productOption({
    id: found.product_id,
    name: found.name,
    hexes: [found.hex],
    sub: `${found.material} · ${stockText(found.sealed, found.open)}`,
    hay: found.name,
  });
}

/** The in-stock products suggested for a model filament, as the picker offers them. */
export function suggested(filament: ModelFilament, options: PickerOptions): FilamentOption[] {
  return filament.similar.map(
    (found) =>
      options.products.find((option) => option.key === productKey(found.product_id)) ??
      similarOption(found),
  );
}

/** The name of the choice each model filament is assigned to, on a saved request. */
export function assignedNames(choices: Choice[]): Map<number, string> {
  const names = new Map<number, string>();
  for (const choice of choices) {
    if (choice.model_filament !== null) names.set(choice.model_filament, choice.name);
  }
  return names;
}
