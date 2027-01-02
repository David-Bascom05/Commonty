/-!
When an original may go, with several devices (docs/design/photos-records.md, When an original
may go; the code is `core/photos/store/src/facts.rs` and `letting.rs`). Keeping a photo is an
adding of its own; a deletion for good takes the addings it knew of, and no others. A pass frees
the file only by what was sent, all of it heard, and the file goes into storage's history, which
nothing empties. No clock is in any of it.

- `order_is_nothing`: two devices that heard the same changes agree, in whatever order they came.
- `putting_back_wins`: an adding no deletion knew of keeps the photo, whatever else comes.
- `freed_only_unwanted`: a file goes only while nothing sent wants the photo.
- `never_lost`: after any run of changes, sends, passes and puttings back, the bytes are there or
  in the history.
- `comes_back`: a photo that is wanted has its file again after one putting back, also where the
  wish was made by a device that was away while the others let the file go.
- `settled_none_unaware`: once every device agreed after it knew of the deletion, and its log is
  read up to there, no wish made without knowing of it is unheard. The history's old version may
  go only then.
-/

namespace Photos.Devices

/-- One change of one photo: an adding that keeps it, or a deletion and the addings it knew. -/
inductive Change
  | keep (n : Nat)
  | gone (knew : List Nat)

/-- Some adding is left that no deletion knew of. -/
def Wanted (cs : List Change) : Prop :=
  ∃ n, Change.keep n ∈ cs ∧ ∀ ks, Change.gone ks ∈ cs → n ∉ ks

theorem order_is_nothing {a b : List Change} (same : ∀ c, c ∈ a ↔ c ∈ b) :
    Wanted a ↔ Wanted b := by
  constructor
  · rintro ⟨n, hn, h⟩
    exact ⟨n, (same _).1 hn, fun ks hk => h ks ((same _).2 hk)⟩
  · rintro ⟨n, hn, h⟩
    exact ⟨n, (same _).2 hn, fun ks hk => h ks ((same _).1 hk)⟩

theorem putting_back_wins {cs more : List Change} {n : Nat} (back : Change.keep n ∈ cs)
    (unaware : ∀ ks, Change.gone ks ∈ cs ++ more → n ∉ ks) : Wanted (cs ++ more) :=
  ⟨n, List.mem_append_left _ back, unaware⟩

/-- What the boxes hold of a photo: the changes sent, its file, and whether an old version of
the file is in the history; and what devices have not sent yet. -/
structure St where
  sent : List Change
  unsent : List Change
  file : Bool
  old : Bool

inductive Op
  | change (c : Change)
  | send
  | free
  | back

open Classical in
/-- One step. `free` and `back` are judged by all that was sent, as a pass that did not hear
everybody does neither (`Device::heard_all`). -/
noncomputable def step (s : St) : Op → St
  | .change c => { s with unsent := c :: s.unsent }
  | .send => { s with sent := s.unsent ++ s.sent, unsent := [] }
  | .free => if s.file = true ∧ ¬ Wanted s.sent then { s with file := false, old := true } else s
  | .back => if s.file = false ∧ s.old = true ∧ Wanted s.sent then { s with file := true } else s

theorem freed_only_unwanted {s : St} {op : Op} (had : s.file = true)
    (went : (step s op).file = false) : ¬ Wanted s.sent := by
  cases op with
  | change c => simp [step, had] at went
  | send => simp [step, had] at went
  | free =>
    intro wanted
    simp [step, had, wanted] at went
  | back => simp [step, had] at went

theorem step_keeps (s : St) (op : Op) (h : s.file = true ∨ s.old = true) :
    (step s op).file = true ∨ (step s op).old = true := by
  cases op with
  | change c => exact h
  | send => exact h
  | free =>
    by_cases c : s.file = true ∧ ¬ Wanted s.sent
    · simp [step, c]
    · simpa only [step, if_neg c] using h
  | back =>
    by_cases c : s.file = false ∧ s.old = true ∧ Wanted s.sent
    · simp [step, c]
    · simpa only [step, if_neg c] using h

theorem never_lost (s : St) (h : s.file = true ∨ s.old = true) :
    ∀ ops : List Op, (ops.foldl step s).file = true ∨ (ops.foldl step s).old = true
  | [] => h
  | op :: ops => never_lost (step s op) (step_keeps s op h) ops

theorem comes_back (s : St) (h : s.file = true ∨ s.old = true) (ops : List Op)
    (wanted : Wanted (ops.foldl step s).sent) :
    (step (ops.foldl step s) .back).file = true := by
  have kept := never_lost s h ops
  generalize ops.foldl step s = t at *
  cases hf : t.file with
  | true => simp [step, hf]
  | false =>
    have ho : t.old = true := by simpa [hf] using kept
    simp [step, hf, ho, wanted]

/-- Each device's log is what it wrote before it agreed, read by the one who asks, and what it
wrote after, knowing of the deletion. -/
theorem settled_none_unaware {C : Type} {logs : List (List C)} {heard : C → Prop}
    {knew : C → Prop}
    (agreed : ∀ l ∈ logs, ∃ before after, l = before ++ after ∧ (∀ c ∈ before, heard c) ∧
      ∀ c ∈ after, knew c) :
    ∀ l ∈ logs, ∀ c ∈ l, ¬ knew c → heard c := by
  intro l hl c hc unaware
  obtain ⟨before, after, rfl, h, k⟩ := agreed l hl
  rcases List.mem_append.1 hc with hb | ha
  · exact h c hb
  · exact absurd (k c ha) unaware

end Photos.Devices
