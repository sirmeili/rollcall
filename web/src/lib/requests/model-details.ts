/** Words for a 3MF's details: its slicer, plates and model filaments. */

import type { ModelDetails, ModelFilament, ModelPart, Slicer } from "#lib/api/requests.ts";

/** "OrcaSlicer 2.5.2", or the name alone when the file gives no version. */
export function slicerText(slicer: Slicer): string {
  return slicer.version ? `${slicer.name} ${slicer.version}` : slicer.name;
}

/** The slicer's time, to the minute: "13 min", "1 h 5 min", "2 h", "under 1 min". */
export function timeText(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  if (minutes < 1) return "under 1 min";
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  if (!hours) return `${rest} min`;
  return rest ? `${hours} h ${rest} min` : `${hours} h`;
}

/** "13 min · 4 g", leaving out what isn't known. */
export function estimateText(seconds: number | null, grams: number | null): string {
  const parts = [];
  if (seconds !== null) parts.push(timeText(seconds));
  if (grams !== null) parts.push(`${grams} g`);
  return parts.join(" · ");
}

/** Every plate's time and grams added up; null when the file isn't sliced. */
export function totals(details: ModelDetails): { seconds: number; grams: number } | null {
  if (!details.sliced) return null;
  let seconds = 0;
  let grams = 0;
  for (const plate of details.plates) {
    seconds += plate.seconds ?? 0;
    grams += plate.grams ?? 0;
  }
  return { seconds, grams };
}

/** A model filament's name: "Filament 2". */
export function filamentName(number: number): string {
  return `Filament ${number}`;
}

/** "Filament 1 · PLA · 3 g", leaving out what isn't known. */
export function filamentText(filament: ModelFilament): string {
  return [
    filamentName(filament.number),
    filament.type,
    filament.grams === null ? null : `${filament.grams} g`,
  ]
    .filter((part) => part !== null)
    .join(" · ");
}

/** A project file's parts on one plate. */
export function partsOn(details: ModelDetails, plate: number): ModelPart[] {
  return details.parts.filter((part) => part.plate === plate);
}
