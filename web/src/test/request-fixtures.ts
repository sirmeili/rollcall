/** Made-up print requests for the unit tests. */

import type { Choice, ModelDetails, PrintRequest, RequestRow } from "#lib/api/requests.ts";

/** A sliced file's details, like the server reads from the owner's sliced fixtures. */
export function slicedDetails(fields: Partial<ModelDetails> = {}): ModelDetails {
  return {
    parser_version: 1,
    slicer: { name: "OrcaSlicer", version: "2.5.2" },
    sliced: true,
    plates: [
      { number: 1, seconds: 774, grams: 4, objects: ["tile.stl"] },
      { number: 2, seconds: 3_900, grams: 1, objects: ["peg.stl"] },
    ],
    model_filaments: [
      { number: 1, type: "PLA", color: "8E9089", grams: 3, similar: [] },
      { number: 2, type: "PLA", color: "000000", grams: 1, similar: [] },
      { number: 3, type: "PETG", color: "C12E1F", grams: 1, similar: [] },
    ],
    parts: [],
    warnings: [],
    ...fields,
  };
}

/** A project file's details: parts and model filaments, but no estimates. */
export function projectDetails(fields: Partial<ModelDetails> = {}): ModelDetails {
  return {
    parser_version: 1,
    slicer: { name: "BambuStudio", version: "02.09.01.70" },
    sliced: false,
    plates: [
      { number: 1, seconds: null, grams: null, objects: ["tile.stl"] },
      { number: 2, seconds: null, grams: null, objects: ["peg.stl"] },
    ],
    model_filaments: [
      { number: 1, type: "PLA", color: "8E9089", grams: null, similar: [] },
      { number: 2, type: "PLA", color: "000000", grams: null, similar: [] },
      { number: 3, type: "PLA", color: "C12E1F", grams: null, similar: [] },
    ],
    parts: [
      { name: "tile.stl", plate: 1, model_filament: 1 },
      { name: "badge.stl", plate: 1, model_filament: 2 },
      { name: "peg.stl", plate: 2, model_filament: 3 },
    ],
    warnings: ["Not sliced: no grams or time in this file."],
    ...fields,
  };
}

export function row(fields: Partial<RequestRow> = {}): RequestRow {
  return {
    id: 41,
    title: "Wingspan insert",
    quantity: 2,
    needed_by: "2026-11-21",
    priority: "urgent",
    status: "submitted",
    requester: { id: 2, username: "sam" },
    model: "both",
    choices: [
      { name: "Blue PLA", hexes: ["0A2CA5"] },
      { name: "Hot Pink PLA Basic", hexes: ["FF69B4"] },
    ],
    created_at: "2026-11-16T15:00:00Z",
    progress: null,
    ...fields,
  };
}

export function choice(fields: Partial<Choice> = {}): Choice {
  return {
    id: 1,
    kind: "catalog_color",
    note: "",
    name: "Hot Pink PLA Basic",
    hexes: ["FF69B4"],
    material: "PLA",
    product_id: null,
    sealed: null,
    open: null,
    catalog_color: "hot-pink",
    color_name: "Hot Pink",
    line: "PLA Basic",
    bambu_code: null,
    in_catalog: true,
    multi_color: false,
    similar: [],
    model_filament: null,
    held: null,
    grams: null,
    short_g: null,
    holds: null,
    available_g: 0,
    shopping: null,
    ...fields,
  };
}

export function request(fields: Partial<PrintRequest> = {}): PrintRequest {
  return {
    id: 41,
    title: "Wingspan insert",
    notes: "The version with the egg tray.",
    quantity: 2,
    needed_by: "2026-11-21",
    priority: "normal",
    link: "https://makerworld.com/models/412877",
    status: "submitted",
    requester: { id: 2, username: "sam" },
    file: { name: "wingspan.3mf", size: 19_503_513, kind: "3mf", missing: false },
    model_details: null,
    photos: [],
    choices: [
      choice({
        kind: "product",
        name: "Blue PLA",
        hexes: ["0A2CA5"],
        id: 1,
        product_id: 7,
        sealed: 2,
        open: 1,
        available_g: 2620,
        catalog_color: null,
        color_name: null,
        line: null,
        note: "main body",
      }),
      choice({
        id: 2,
        similar: [
          {
            product_id: 9,
            name: "Magenta PLA",
            hex: "EC008C",
            material: "PLA",
            delta_e: 4,
            sealed: 1,
            open: 0,
            different_material: false,
          },
        ],
      }),
    ],
    history: [
      {
        kind: "priority_changed",
        username: "dana",
        token_name: null,
        at: "2026-11-17T15:00:00Z",
        fields: null,
        from_value: "urgent",
        to_value: "normal",
        note: null,
        automatic: false,
        printer_name: null,
      },
      {
        kind: "edited",
        username: "sam",
        token_name: null,
        at: "2026-11-17T10:00:00Z",
        fields: ["notes", "needed_by"],
        from_value: null,
        to_value: null,
        note: null,
        automatic: false,
        printer_name: null,
      },
      {
        kind: "submitted",
        username: "sam",
        token_name: null,
        at: "2026-11-16T15:00:00Z",
        fields: null,
        from_value: null,
        to_value: null,
        note: "From the shared folder",
        automatic: false,
        printer_name: null,
      },
    ],
    created_at: "2026-11-16T15:00:00Z",
    updated_at: "2026-11-17T15:00:00Z",
    can_edit: false,
    can_change_priority: false,
    can_change_photos: false,
    can_change_holds: false,
    moves: [],
    attempt: 1,
    store_address: "https://store.example",
    job_count: 1,
    progress: null,
    print_jobs: [{ attempt: 1, jobs: [] }],
    filament_cost: null,
    next_to_print: [],
    can_mark_next_to_print: false,
    can_change_job_count: false,
    can_link_print_job: false,
    can_fix_print_jobs: false,
    can_correct_usage: false,
    collection: null,
    can_change_collection: false,
    ...fields,
  };
}
