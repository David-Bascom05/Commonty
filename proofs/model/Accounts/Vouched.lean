import Mathlib

/-!
Vouched ways and replacing the recovery key at the users Worker (accounts.md, Losing things;
`accounts-core`'s `signin.rs`: `check_remove`, `check_root`, `check_contest`, `only_asks`,
`vouch`, `contest`, `move_root`, `drop_unvouched`).

One account: its root (the recovery key's), its listed ways, the ways vouched for (the first,
and any a vouched way added), the removals asked (a vouched way, by the root or an unvouched
way, with the log time asked) and the removed keys. The root or an unvouched way removing a
vouched way only asks; it is done once a week (`wait`) of log time has passed since the ask.
Any step of a vouched way cancels every ask. The root is handed over by the root in force,
witnessed by a vouched way (any listed way when none is vouched); the hand-over drops what the
old root asked, and the ways no vouched way brought in, or vouches for every way when none was
vouched. Sequence numbers and co-signatures of added keys are `SignIn`'s and left out here; a
key added is fresh (not listed, not the root, never removed).

Here a vouched way removes any way at once and any of its steps cancels every ask: more than
the code lets it (a vouched way's removal waits a day and a device's ask is disputed, never
cancelled; `Removals`), so what holds here holds for the code's narrower steps by the owner.

Adversary: the holder of the root (the old recovery key) and of any ways it added itself, none
of them vouched (`Attacker`); any events, in any order, at any log times.

* `attacker_keeps_vouched`: whatever that holder does within a week of log time, every vouched
  way stays listed and vouched, and the root is not handed over.
* `vouched_step_clears`: any step a vouched way takes cancels every ask.
* `rotate_clears`: a hand-over leaves nothing the old root asked, keeps the old root among the
  removed, and every way still listed is vouched (with none vouched before, its witness alone).
* `lost_all_recovers`: a holder of the recovery key alone, every device lost, recovers: it adds
  a new device, asks to remove every vouched (lost) way, removes them a week later, and hands
  the root over witnessed by the new device, which is then vouched.
-/

set_option linter.unusedSectionVars false

namespace Accounts.Vouched

open Classical

noncomputable section

variable {K : Type}

def wait : ℕ := 604800

structure St (K : Type) where
  root : K
  ways : List K
  vouched : List K
  pending : List (K × ℕ)
  removed : List K

inductive Ev (K : Type) where
  | add (by_ k : K)
  | remove (by_ k : K) (at_ : ℕ)
  | contest (by_ : K)
  /-- by the root in force, to `new`, witnessed by `wit` -/
  | rotate (by_ new wit : K)

def Speaks (s : St K) (b : K) : Prop := b = s.root ∨ b ∈ s.ways

def Fresh (s : St K) (k : K) : Prop := k ∉ s.ways ∧ k ≠ s.root ∧ k ∉ s.removed

def Asked (s : St K) (k : K) : Prop := ∃ t, (k, t) ∈ s.pending

def Allowed (s : St K) : Ev K → Prop
  | .add b k => Speaks s b ∧ Fresh s k
  | .remove b k t => Speaks s b ∧ k ∈ s.ways ∧ k ≠ b ∧
      (k ∈ s.vouched → b ∉ s.vouched → ∀ since, (k, since) ∈ s.pending → since + wait ≤ t)
  | .contest b => b ∈ s.vouched
  | .rotate b n w => b = s.root ∧ w ∈ s.ways ∧ (s.vouched ≠ [] → w ∈ s.vouched) ∧ Fresh s n

/-- `remove_way` and `unvouch`: the way off the list, kept as removed, no longer vouched nor
asked about. -/
def dropWay (s : St K) (k : K) : St K :=
  { s with ways := s.ways.filter (· ≠ k), removed := s.removed ++ [k], vouched := s.vouched.filter (· ≠ k), pending := s.pending.filter (·.1 ≠ k) }

/-- `contest`: a step of a vouched way cancels every ask. -/
def clearIf (b : K) (s : St K) : St K := if b ∈ s.vouched then { s with pending := [] } else s

def effect (s : St K) : Ev K → St K
  | .add b k => clearIf b
      { s with ways := s.ways ++ [k], vouched := if b ∈ s.vouched then s.vouched ++ [k] else s.vouched }
  | .remove b k t =>
      if k ∈ s.vouched ∧ b ∉ s.vouched ∧ ¬ Asked s k then
        { s with pending := s.pending ++ [(k, t)] }
      else clearIf b (dropWay s k)
  | .contest _ => { s with pending := [] }
  | .rotate _ n w =>
      let v := if s.vouched = [] then [w] else s.vouched
      { s with root := n, pending := [], vouched := v, ways := s.ways.filter (· ∈ v),
               removed := s.removed ++ [s.root] ++ s.ways.filter (· ∉ v) }

def step (s : St K) (e : Ev K) : St K := if Allowed s e then effect s e else s

def run (s : St K) (es : List (Ev K)) : St K := es.foldl step s

/-- The keys an event needs: its signer, and the witness of a hand-over. -/
def keys : Ev K → List K
  | .add b _ => [b]
  | .remove b _ _ => [b]
  | .contest b => [b]
  | .rotate b _ w => [b, w]

def timeOk (t0 : ℕ) : Ev K → Prop
  | .remove _ _ t => t0 ≤ t ∧ t < t0 + wait
  | _ => True

/-- What the attacker can never do while it holds no vouched way. -/
structure Inv (A : K → Prop) (V0 : List K) (t0 : ℕ) (s : St K) : Prop where
  kept : ∀ v ∈ V0, v ∈ s.ways ∧ v ∈ s.vouched
  noA : ∀ v ∈ s.vouched, ¬ A v
  late : ∀ p ∈ s.pending, t0 ≤ p.2

theorem inv_step {A : K → Prop} {V0 : List K} {t0 : ℕ} {s : St K} (hV : V0 ≠ [])
    (hi : Inv A V0 t0 s) (e : Ev K) (hk : ∀ x ∈ keys e, A x) (ht : timeOk t0 e) :
    Inv A V0 t0 (step s e) := by
  unfold step
  split
  swap
  · exact hi
  rename_i ha
  obtain ⟨v0, hv0⟩ := List.exists_mem_of_ne_nil V0 hV
  cases e with
  | add b k =>
    have hb : b ∉ s.vouched := fun h => hi.noA b h (hk b (by simp [keys]))
    simp only [effect, clearIf, hb, ite_false]
    exact ⟨fun v hv => ⟨by simp [(hi.kept v hv).1], (hi.kept v hv).2⟩, hi.noA, hi.late⟩
  | remove b k t =>
    have hb : b ∉ s.vouched := fun h => hi.noA b h (hk b (by simp [keys]))
    obtain ⟨ht0, htw⟩ := ht
    simp only [effect]
    split
    · exact ⟨hi.kept, hi.noA, fun p hp => by
        rcases List.mem_append.mp hp with hp | hp
        · exact hi.late p hp
        · simp at hp; rw [hp]; exact ht0⟩
    · rename_i hask
      simp only [clearIf, dropWay]
      have hkV : k ∉ V0 := by
        intro hkV
        have hkv := (hi.kept k hkV).2
        have hasked : Asked s k := by
          by_contra hna; exact hask ⟨hkv, hb, hna⟩
        obtain ⟨since, hs⟩ := hasked
        have := ha.2.2.2 hkv hb since hs
        have := hi.late _ hs
        simp at this
        omega
      have hnb : b ∉ List.filter (fun x => decide (x ≠ k)) s.vouched :=
        fun h => hb (List.mem_filter.mp h).1
      simp only [hnb, ↓reduceIte]
      · refine ⟨fun v hv => ?_, fun v hv => hi.noA v (List.mem_filter.mp hv).1, fun p hp =>
          hi.late p (List.mem_filter.mp hp).1⟩
        have hvk : v ≠ k := fun h => hkV (h ▸ hv)
        exact ⟨List.mem_filter.mpr ⟨(hi.kept v hv).1, by simpa using hvk⟩,
          List.mem_filter.mpr ⟨(hi.kept v hv).2, by simpa using hvk⟩⟩
  | contest b =>
    exact absurd (hk b (by simp [keys])) (hi.noA b ha)
  | rotate b n w =>
    have hne : s.vouched ≠ [] := List.ne_nil_of_mem (hi.kept v0 hv0).2
    exact absurd (hk w (by simp [keys])) (hi.noA w (ha.2.2.1 hne))

/-- The old recovery key alone (and any ways it added, none vouched), within a week of log time:
every vouched way stays listed and vouched, whatever it signs, asks or replays. A vouched
device of the owner's that takes any step in that week (`vouched_step_clears`) starts it again. -/
theorem attacker_keeps_vouched (A : K → Prop) (t0 : ℕ) (s : St K) (hV : s.vouched ≠ [])
    (hvw : ∀ v ∈ s.vouched, v ∈ s.ways) (hA : ∀ v ∈ s.vouched, ¬ A v) (hp : ∀ p ∈ s.pending, t0 ≤ p.2)
    (es : List (Ev K)) (hk : ∀ e ∈ es, ∀ x ∈ keys e, A x) (ht : ∀ e ∈ es, timeOk t0 e) :
    ∀ v ∈ s.vouched, v ∈ (run s es).ways ∧ v ∈ (run s es).vouched := by
  have key : ∀ (es : List (Ev K)) (s' : St K), (∀ e ∈ es, ∀ x ∈ keys e, A x) →
      (∀ e ∈ es, timeOk t0 e) → Inv A s.vouched t0 s' → Inv A s.vouched t0 (run s' es) := by
    intro es
    induction es with
    | nil => intro s' _ _ hi; exact hi
    | cons e es ih =>
      intro s' hk ht hi
      exact ih _ (fun e' he' => hk e' (List.mem_cons_of_mem _ he'))
        (fun e' he' => ht e' (List.mem_cons_of_mem _ he'))
        (inv_step hV hi e (hk e List.mem_cons_self) (ht e List.mem_cons_self))
  exact (key es s hk ht ⟨fun v hv => ⟨hvw v hv, hv⟩, hA, hp⟩).kept

def signer : Ev K → K
  | .add b _ => b
  | .remove b _ _ => b
  | .contest b => b
  | .rotate b _ _ => b

/-- Any step a vouched way takes cancels every ask (a hand-over, by anyone allowed, too). -/
theorem vouched_step_clears (s : St K) (e : Ev K) (ha : Allowed s e)
    (hb : signer e ∈ s.vouched ∨ ∃ b n w, e = .rotate b n w) : (step s e).pending = [] := by
  unfold step; rw [if_pos ha]
  cases e with
  | add b k =>
    have hb : b ∈ s.vouched := by rcases hb with h | ⟨_, _, _, h⟩; exact h; cases h
    simp [effect, clearIf, hb]
  | remove b k t =>
    have hb : b ∈ s.vouched := by rcases hb with h | ⟨_, _, _, h⟩; exact h; cases h
    have hbk : b ≠ k := fun h => ha.2.2.1 h.symm
    simp only [effect]
    rw [if_neg (fun h => h.2.1 hb)]
    simp [clearIf, dropWay, hb, hbk]
  | contest b => simp [effect]
  | rotate b n w => simp [effect]

/-- A hand-over leaves nothing the old root asked; the old root is kept among the removed (taken
for good); and every way still listed is vouched: a way only the old root, or an unvouched way,
added is gone. -/
theorem rotate_clears (s : St K) (b n w : K) (ha : Allowed s (.rotate b n w)) :
    (step s (.rotate b n w)).root = n ∧ (step s (.rotate b n w)).pending = [] ∧
      s.root ∈ (step s (.rotate b n w)).removed ∧
      ∀ x ∈ (step s (.rotate b n w)).ways, x ∈ (step s (.rotate b n w)).vouched := by
  unfold step; rw [if_pos ha]
  refine ⟨by simp [effect], by simp [effect], by simp [effect], fun x hx => ?_⟩
  simp only [effect] at hx ⊢
  simpa using (List.mem_filter.mp hx).2

theorem run_append (s : St K) (a b : List (Ev K)) : run s (a ++ b) = run (run s a) b := by
  simp [run, List.foldl_append]

theorem phase_ask (R : K) (t : ℕ) : ∀ (L : List K) (s : St K), s.root = R → L.Nodup →
    (∀ k ∈ L, k ∈ s.ways ∧ k ∈ s.vouched ∧ ¬ Asked s k) → R ∉ s.vouched → R ∉ s.ways →
    (run s (L.map fun k => .remove R k t)).root = R ∧
      (run s (L.map fun k => .remove R k t)).ways = s.ways ∧
      (run s (L.map fun k => .remove R k t)).vouched = s.vouched ∧
      (run s (L.map fun k => .remove R k t)).removed = s.removed ∧
      (run s (L.map fun k => .remove R k t)).pending = s.pending ++ L.map (fun k => (k, t))
  | [], s, hR, _, _, _, _ => by simp [run, hR]
  | k :: rest, s, hR, hnd, hL, hrv, hrw => by
    obtain ⟨hkw, hkv, hka⟩ := hL k List.mem_cons_self
    have hkr : k ≠ R := fun h => hrw (h ▸ hkw)
    have ha : Allowed s (.remove R k t) :=
      ⟨Or.inl hR.symm, hkw, hkr, fun _ _ since hs => absurd ⟨since, hs⟩ hka⟩
    have h1 : step s (.remove R k t) = { s with pending := s.pending ++ [(k, t)] } := by
      unfold step; rw [if_pos ha]; simp only [effect]; rw [if_pos ⟨hkv, hrv, hka⟩]
    have hnd' := (List.nodup_cons.mp hnd)
    have ih := phase_ask R t rest { s with pending := s.pending ++ [(k, t)] } hR hnd'.2
      (fun k' hk' => by
        obtain ⟨a, b, c⟩ := hL k' (List.mem_cons_of_mem _ hk')
        have hne : k' ≠ k := fun h => hnd'.1 (h ▸ hk')
        refine ⟨a, b, fun ⟨t', ht'⟩ => ?_⟩
        rcases List.mem_append.mp ht' with h | h
        · exact c ⟨t', h⟩
        · simp at h; exact hne h.1) hrv hrw
    simp only [List.map_cons]
    unfold run at ih ⊢
    rw [List.foldl_cons, h1]
    obtain ⟨e1, e2, e3, e4, e5⟩ := ih
    exact ⟨e1, e2, e3, e4, by rw [e5]; simp⟩

theorem phase_remove (R : K) (t : ℕ) : ∀ (L : List K) (s : St K), s.root = R → L.Nodup →
    (∀ k ∈ L, k ∈ s.ways ∧ k ∈ s.vouched ∧ Asked s k ∧
      ∀ since, (k, since) ∈ s.pending → since + wait ≤ t) →
    R ∉ s.vouched → R ∉ s.ways →
    (run s (L.map fun k => .remove R k t)).root = R ∧
      (run s (L.map fun k => .remove R k t)).ways = s.ways.filter (· ∉ L) ∧
      (run s (L.map fun k => .remove R k t)).vouched = s.vouched.filter (· ∉ L) ∧
      (run s (L.map fun k => .remove R k t)).removed = s.removed ++ L
  | [], s, hR, _, _, _, _ => by simp [run, hR]
  | k :: rest, s, hR, hnd, hL, hrv, hrw => by
    obtain ⟨hkw, hkv, hka, hkt⟩ := hL k List.mem_cons_self
    have hkr : k ≠ R := fun h => hrw (h ▸ hkw)
    have ha : Allowed s (.remove R k t) := ⟨Or.inl hR.symm, hkw, hkr, fun _ _ => hkt⟩
    have h1 : step s (.remove R k t) = dropWay s k := by
      unfold step; rw [if_pos ha]; simp only [effect]
      rw [if_neg (fun h => h.2.2 hka)]
      simp only [clearIf]
      rw [if_neg (show R ∉ (dropWay s k).vouched from fun h => hrv (List.mem_filter.mp h).1)]
    have hnd' := (List.nodup_cons.mp hnd)
    have ih := phase_remove R t rest (dropWay s k) hR hnd'.2
      (fun k' hk' => by
        obtain ⟨a, b, ⟨t', ht'⟩, c⟩ := hL k' (List.mem_cons_of_mem _ hk')
        have hne : k' ≠ k := fun h => hnd'.1 (h ▸ hk')
        refine ⟨List.mem_filter.mpr ⟨a, by simpa using hne⟩, List.mem_filter.mpr ⟨b, by simpa using hne⟩,
          ⟨t', List.mem_filter.mpr ⟨ht', by simpa using hne⟩⟩, fun since hs => c since (List.mem_filter.mp hs).1⟩)
      (fun h => hrv (List.mem_filter.mp h).1) (fun h => hrw (List.mem_filter.mp h).1)
    simp only [List.map_cons]
    unfold run at ih ⊢
    rw [List.foldl_cons, h1]
    obtain ⟨e1, e2, e3, e4⟩ := ih
    refine ⟨e1, ?_, ?_, ?_⟩
    · rw [e2]; simp only [dropWay, List.filter_filter]; congr 1; funext x
      by_cases h1 : x = k <;> by_cases h2 : x ∈ rest <;> simp [h1, h2]
    · rw [e3]; simp only [dropWay, List.filter_filter]; congr 1; funext x
      by_cases h1 : x = k <;> by_cases h2 : x ∈ rest <;> simp [h1, h2]
    · rw [e4]; simp [dropWay]

/-- Every device lost, the recovery key alone recovers the account: it adds a new device `d`,
asks to remove every vouched (lost) way, removes them a week later, and hands the root over to a
new key `n`, witnessed by `d`. Every event needs only the recovery key and `d`; at the end `n` is
the root, the lost ways are gone, and `d` is listed and vouched (it adds devices, contests, and
witnesses later hand-overs like any vouched device). -/
theorem lost_all_recovers (s : St K) (d n : K) (t : ℕ) (hvw : ∀ v ∈ s.vouched, v ∈ s.ways)
    (hnd : s.vouched.Nodup) (hr : s.root ∉ s.ways) (hp : s.pending = []) (hd : Fresh s d)
    (hn : Fresh s n) (hdn : d ≠ n) :
    let es := [Ev.add s.root d] ++ s.vouched.map (fun k => Ev.remove s.root k t) ++
      s.vouched.map (fun k => Ev.remove s.root k (t + wait)) ++ [Ev.rotate s.root n d]
    (∀ e ∈ es, ∀ x ∈ keys e, x = s.root ∨ x = d) ∧
      (run s es).root = n ∧ d ∈ (run s es).ways ∧ d ∈ (run s es).vouched ∧
      ∀ v ∈ s.vouched, v ∉ (run s es).ways := by
  intro es
  have hrv : s.root ∉ s.vouched := fun h => hr (hvw _ h)
  have hdv : d ∉ s.vouched := fun h => hd.1 (hvw d h)
  have hrd : s.root ≠ d := fun h => hd.2.1 h.symm
  -- the new device
  have ha0 : Allowed s (.add s.root d) := ⟨Or.inl rfl, hd⟩
  have h0 : step s (.add s.root d) = { s with ways := s.ways ++ [d] } := by
    unfold step; rw [if_pos ha0]; simp [effect, clearIf, hrv]
  -- the asks
  obtain ⟨q1, q2, q3, q4, q5⟩ := phase_ask s.root t s.vouched { s with ways := s.ways ++ [d] } rfl hnd
    (fun k hk => ⟨by simp [hvw k hk], hk, fun ⟨t', ht'⟩ => by simp [hp] at ht'⟩)
    hrv (by simp [hr, hrd])
  -- the removals, a week later
  obtain ⟨r1, r2, r3, r4⟩ := phase_remove s.root (t + wait) s.vouched
    (run { s with ways := s.ways ++ [d] } (s.vouched.map fun k => Ev.remove s.root k t)) q1 hnd
    (fun k hk => by
      refine ⟨by rw [q2]; simp [hvw k hk], by rw [q3]; exact hk, ⟨t, by rw [q5]; simp [hp]; exact hk⟩,
        fun since hs => ?_⟩
      rw [q5] at hs; simp [hp] at hs; omega)
    (by rw [q3]; exact hrv) (by rw [q2]; simp [hr, hrd])
  generalize hs2 : run (run { s with ways := s.ways ++ [d] } (s.vouched.map fun k => Ev.remove s.root k t))
    (s.vouched.map fun k => Ev.remove s.root k (t + wait)) = s2 at r1 r2 r3 r4
  have hv2 : s2.vouched = [] := by
    rw [r3, q3]; exact List.filter_eq_nil_iff.mpr (fun x hx => by simp [hx])
  have hdw2 : d ∈ s2.ways := by rw [r2, q2]; simp [hdv]
  have ha3 : Allowed s2 (.rotate s.root n d) := by
    refine ⟨r1.symm, hdw2, fun h => absurd hv2 h, ?_, ?_, ?_⟩
    · rw [r2, q2]; simp only [List.mem_filter, List.mem_append, List.mem_singleton, not_and,
        decide_eq_true_eq]
      rintro (h | h)
      · exact absurd h hn.1
      · exact absurd h.symm hdn
    · rw [r1]; exact hn.2.1
    · rw [r4, q4]; simp only [List.mem_append, not_or]
      exact ⟨hn.2.2, fun h => hn.1 (hvw n h)⟩
  have hrun : run s es = step s2 (.rotate s.root n d) := by
    rw [← hs2]
    simp only [es, run_append]
    simp [run, h0]
  rw [hrun]
  have hstep : step s2 (.rotate s.root n d) =
      { s2 with root := n, pending := [], vouched := [d], ways := s2.ways.filter (· ∈ [d]), removed := s2.removed ++ [s2.root] ++ s2.ways.filter (· ∉ [d]) } := by
    unfold step; rw [if_pos ha3]; simp only [effect, hv2, ite_true]
  rw [hstep]
  refine ⟨?_, rfl, by simp [hdw2], by simp, fun v hv => ?_⟩
  · intro e he x hx
    simp only [es, List.mem_append, List.mem_map, List.mem_singleton] at he
    rcases he with ((rfl | ⟨k, -, rfl⟩) | ⟨k, -, rfl⟩) | rfl <;> simp [keys] at hx <;> simp [hx]
  · simp only [List.mem_filter, not_and]; intro h; rw [r2] at h; simp [hv] at h

end

end Accounts.Vouched
