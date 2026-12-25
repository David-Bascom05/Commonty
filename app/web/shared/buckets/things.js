// What is in the buckets made on this device, for the screens that search
// them (docs/design/buckets.md)
"use strict";

import { invoke, fail } from "../../app.js";

// every object in every bucket, each with its bucket and its name in small
// letters. That the buckets cannot be listed is thrown; one bucket that
// cannot be read is said here, and hides none of the others
export async function bucketThings(every) {
  const bucketed = (action) => invoke("buckets", { action });
  const names = await bucketed({ do: "names", every });
  const lists = await Promise.allSettled(names.map((b) => bucketed({ do: "files", name: b })
    .then((things) => things.map((t) => ({ name: t.name, size: t.size, time: t.time, bucket: b, low: t.name.toLowerCase() })))));
  const unread = lists.find((l) => l.status === "rejected");
  if (unread) fail(unread.reason);
  return lists.flatMap((l) => l.value ?? []);
}
