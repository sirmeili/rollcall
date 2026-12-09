/** What a collection holds, as the delete confirmation names it. */

import type { Collection } from "#lib/api/collections.ts";

/** "Delete Sensor holders? Its 2 print jobs are kept, just taken out of it.", or "What is
 * in it is kept" for an empty one. */
export function deleteQuestion(collection: Collection): string {
  const jobs = collection.print_jobs.length;
  const kept =
    jobs === 0
      ? "What is in it is kept"
      : jobs === 1
        ? "Its 1 print job is kept"
        : `Its ${jobs} print jobs are kept`;
  return `Delete ${collection.name}? ${kept}, just taken out of it.`;
}
