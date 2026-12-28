// What the row of one of your boxes says of it (Settings, Hardware): when it
// was last heard, or that it has not been reached since (20 minutes, as the
// alerts service counts a box silent), and that it was on its battery then
"use strict";

export function boxMeta(b, now = Date.now() / 1000) {
  if (b.lifecycle === "gone") return "Never finished joining, or retired over a month ago";
  if (b.lifecycle === "unknown") return "The control service did not answer";
  if (!b.seen) return "Not heard from yet";
  const when = new Date(b.seen * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
  const power = b.onBattery ? `On battery${b.batteryPercent == null ? "" : `, ${b.batteryPercent}%`} · ` : "";
  return `${power}${now - b.seen >= 20 * 60 ? "Not reached since" : "Last heard"} ${when}`;
}
