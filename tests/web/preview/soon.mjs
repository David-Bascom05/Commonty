// Whether something ended soon, by what this process worked itself: other work
// on the machine takes nothing from it, as it does by the clock.
export function worked() {
  const began = process.cpuUsage();
  return () => { const { user, system } = process.cpuUsage(began); return Math.round((user + system) / 1000); };
}
