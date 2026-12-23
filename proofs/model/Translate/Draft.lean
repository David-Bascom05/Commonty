/-!
The translator's decoding (docs/design/translator.md, Decoding;
core/translate/native/mt.cpp, core/translate/src/policy.rs).

`next` is the model: the token it chooses after a context. It is any
function, so nothing here depends on which model runs. The proofs take the
batched evaluation to give the same choices as one token at a time, as it
does in exact arithmetic; rounding is what the benchmark's comparison with
`--plain` checks.
-/

namespace Translate.Draft

variable {T : Type} [DecidableEq T]

/-- One token at a time: `n` choices, each made after the ones before it -/
def greedy (next : List T → T) : List T → Nat → List T
  | _, 0 => []
  | ctx, n + 1 => next ctx :: greedy next (ctx ++ [next ctx]) n

/-- The part of a draft the model agrees with, in order, up to the first
token it would not have chosen -/
def checked (next : List T → T) : List T → List T → List T
  | _, [] => []
  | ctx, d :: ds => if next ctx = d then d :: checked next (ctx ++ [d]) ds else []

/-- Check the draft, then go on one token at a time -/
def drafted (next : List T → T) (ctx draft : List T) (n : Nat) : List T :=
  let ok := (checked next ctx draft).take n
  ok ++ greedy next (ctx ++ ok) (n - ok.length)

omit [DecidableEq T] in
theorem greedy_length (next : List T → T) (n : Nat) :
    ∀ ctx, (greedy next ctx n).length = n := by
  induction n with
  | zero => intro ctx; rfl
  | succ n ih => intro ctx; simp [greedy, ih]

omit [DecidableEq T] in
/-- A shorter decoding is the start of a longer one: stopping early (the
bounded look-ahead) changes how much is said, never what -/
theorem greedy_take (next : List T → T) (n : Nat) :
    ∀ ctx m, m ≤ n → (greedy next ctx n).take m = greedy next ctx m := by
  induction n with
  | zero => intro ctx m h; obtain rfl : m = 0 := by omega
            rfl
  | succ n ih =>
    intro ctx m h
    cases m with
    | zero => rfl
    | succ m => simp only [greedy, List.take_succ_cons]; rw [ih _ m (by omega)]

/-- Whatever the draft, the words are those of decoding one at a time -/
theorem drafted_eq_greedy (next : List T → T) (draft : List T) :
    ∀ ctx n, drafted next ctx draft n = greedy next ctx n := by
  induction draft with
  | nil => intro ctx n; simp [drafted, checked]
  | cons d ds ih =>
    intro ctx n
    cases n with
    | zero => simp [drafted, greedy]
    | succ n =>
      by_cases h : next ctx = d
      · have := ih (ctx ++ [d]) n
        simp only [drafted] at this
        simp [drafted, checked, greedy, h, List.append_assoc] at this ⊢
        exact this
      · simp [drafted, checked, h]

/-- How many of the front of two translations agree -/
def agree : List T → List T → Nat
  | a :: as, b :: bs => if a = b then agree as bs + 1 else 0
  | _, _ => 0

/-- What two translations agree on is never longer than the earlier one: a
step can commit nothing past it, so making more in that step serves only the
next -/
theorem agree_le (new old : List T) : agree new old ≤ old.length := by
  induction new generalizing old with
  | nil => simp [agree]
  | cons a as ih =>
    cases old with
    | nil => simp [agree]
    | cons b bs => simp only [agree]; split <;> simp [ih bs]

/-- And only the first `old.length` tokens of the new one matter to it -/
theorem agree_take (new old : List T) (m : Nat) (h : old.length ≤ m) :
    agree (new.take m) old = agree new old := by
  induction new generalizing old m with
  | nil => simp
  | cons a as ih =>
    cases old with
    | nil => cases m <;> simp [agree]
    | cons b bs =>
      cases m with
      | zero => simp at h
      | succ m =>
        simp only [List.take_succ_cons, agree]
        rw [ih bs m (by simpa using h)]

end Translate.Draft
