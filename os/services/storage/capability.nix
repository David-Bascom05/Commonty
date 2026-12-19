# Which boxes keep members' files, from what a box reports of itself
# (fleet/boxes/<box>.json), never set by hand per box.
{ lib }:
{
  # Below this the storage daemons cannot reserve one maximum frame
  # (core/storage: four 30 MiB copies within a sixteenth of RAM), so a
  # smaller box stores nothing rather than failing at every request.
  minimumMemoryGiB = 2;
  stores = { memoryGiB }: memoryGiB >= 2;
}
