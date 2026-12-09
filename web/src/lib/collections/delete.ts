/** What deleting a collection asks first (#417): how much is in it, all kept and just taken
 * out of it. */

import type { Collection } from "#lib/api/collections.ts";

/** "1 request", "3 requests" */
function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`;
}

/** What the collection holds, each kind counted; empty for an empty collection. */
export function contents(collection: Collection): string[] {
  const found: string[] = [];
  if (collection.requests.length) {
    found.push(count(collection.requests.length, "request", "requests"));
  }
  return found;
}

/** "Delete Sensor holders? Its 2 requests are kept, just taken out of it." */
export function deleteQuestion(collection: Collection): string {
  const held = contents(collection);
  if (!held.length)
    return `Delete ${collection.name}? What is in it is kept, just taken out of it.`;
  const total = collection.requests.length;
  const verb = held.length === 1 && total === 1 ? "is" : "are";
  return `Delete ${collection.name}? Its ${held.join(" and ")} ${verb} kept, just taken out of it.`;
}
