/** What a collection holds, as the delete confirmation names it. */

import type { Collection } from "#lib/api/collections.ts";

/** "1 request", "3 print jobs" */
function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** "Delete Sensor holders? Its 2 requests and 1 print job are kept, just taken out of it.",
 * or "What is in it is kept" for an empty one. */
export function deleteQuestion(collection: Collection): string {
  const requests = collection.requests.length;
  const jobs = collection.print_jobs.length;
  const held = [
    ...(requests ? [count(requests, "request", "requests")] : []),
    ...(jobs ? [count(jobs, "print job", "print jobs")] : []),
  ];
  const kept =
    held.length === 0
      ? "What is in it is kept"
      : `Its ${held.join(" and ")} ${requests + jobs === 1 ? "is" : "are"} kept`;
  return `Delete ${collection.name}? ${kept}, just taken out of it.`;
}
