import Mathlib

/-!
Room in an account chain (storage.md, Room; `store/src/account.rs` `room_ok`, `device_run`, and
the storage Worker's `accountCheck`).

A chain is modelled by who signed each link after the first: `true` for the recovery key (the root
in force), `false` for a device. A device's link is taken only while fewer than `deviceRun` device
links follow the root's last one; the root's link starts the count again.

* `run_bounded`: in every chain built by these steps, no `deviceRun + 1` device links come in a
  row.
* `root_resets`: after a root link, the devices may sign `deviceRun` links again.
* `device_refused_at_run`: with `deviceRun` device links in a row, a device's link is refused.
-/

namespace Storage.Room

def deviceRun : ℕ := 10

/-- device links since the root's last one, the newest link last -/
def run (l : List Bool) : ℕ := ((l.reverse).takeWhile (· = false)).length

/-- a link signed by the root (`true`) or a device (`false`) is taken -/
def Takes (l : List Bool) (byRoot : Bool) : Prop := byRoot = true ∨ run l < deviceRun

inductive Chain : List Bool → Prop
  | nil : Chain []
  | step {l : List Bool} {b : Bool} : Chain l → Takes l b → Chain (l ++ [b])

theorem run_append_true (l : List Bool) : run (l ++ [true]) = 0 := by
  simp [run, List.reverse_append]

theorem run_append_false (l : List Bool) : run (l ++ [false]) = run l + 1 := by
  simp [run, List.reverse_append]

theorem run_bounded {l : List Bool} (h : Chain l) : run l ≤ deviceRun := by
  induction h with
  | nil => simp [run]
  | @step l b _ ht ih =>
    cases b with
    | true => rw [run_append_true]; exact Nat.zero_le _
    | false =>
      rw [run_append_false]
      rcases ht with h | h
      · cases h
      · omega

theorem root_resets (l : List Bool) : Takes (l ++ [true]) false := by
  right; rw [run_append_true]; simp [deviceRun]

theorem device_refused_at_run {l : List Bool} (h : run l = deviceRun) : ¬ Takes l false := by
  rintro (h' | h')
  · cases h'
  · omega

end Storage.Room
