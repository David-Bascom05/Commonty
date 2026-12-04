import Mathlib

/-!
accounts.md "What is proved", item 2: a name is only a name.

`ValidName` is the username rule as `accounts-core`'s `username::valid` checks it (the Aeneas
proofs in `proofs/code/accounts-lean` show the Rust function decides exactly this predicate, on the
same byte list). A `Name` is a byte list with its proof; everything that puts a name into a
path, a page or a command takes a `Name`, so nothing unchecked reaches them.

* `validName_bytes`: every byte of a valid name is `a-z`, `0-9` or `-`.
* `name_safe`: so a valid name has no byte any path, page, shell or URL treats specially
  (`/`, `\`, `.`, quotes, `<`, `>`, `&`, `$`, spaces, controls, `%`, ...), is never `.` or `..`,
  never empty and never starts with `-` (so it is never read as an option).
-/

namespace Accounts

/-- The bytes a name may hold. -/
def NameByte (b : ℕ) : Prop := (97 ≤ b ∧ b ≤ 122) ∨ (48 ≤ b ∧ b ≤ 57) ∨ b = 45

instance (b : ℕ) : Decidable (NameByte b) := by unfold NameByte; infer_instance

/-- Length 2 to 39, allowed bytes, no hyphen first, last or twice in a row. -/
def WellFormed (s : List ℕ) : Prop :=
  2 ≤ s.length ∧ s.length ≤ 39 ∧ (∀ i (h : i < s.length), NameByte s[i]) ∧
  (∀ h : 0 < s.length, s[0] ≠ 45) ∧ (∀ h : 0 < s.length, s[s.length - 1] ≠ 45) ∧
  (∀ i (h : i < s.length - 1), ¬ (s[i]'(by omega) = 45 ∧ s[i + 1]'(by omega) = 45))

instance (s : List ℕ) : Decidable (WellFormed s) := by unfold WellFormed; infer_instance

/-- The reserved words, in `username::reserved_is` order. -/
def reservedStrings : List String :=
  ["admin", "administrator", "root", "system", "owner", "staff", "support", "help",
   "security", "abuse", "moderator", "postmaster", "hostmaster", "webmaster", "noreply", "no-reply",
   "mail", "email", "www", "api", "git", "code", "id", "auth",
   "metrics", "docs", "status", "files", "photos", "chat", "calendar", "contacts",
   "passwords", "backups", "demo", "relay", "unlock", "alerts", "storage", "login",
   "logout", "signin", "signup", "sign-in", "sign-up", "register", "account", "accounts",
   "settings", "profile", "new", "explore", "search", "about", "invite", "invites",
   "org", "orgs", "organisation", "organization", "team", "teams", "commonty", "fleet",
   "box", "boxes", "worker", "null", "undefined", "anonymous", "guest", "everyone",
   "public", "private", "me", "self"]

def reservedWords : List (List ℕ) := reservedStrings.map fun w => w.toList.map Char.toNat

def ValidName (s : List ℕ) : Prop := WellFormed s ∧ s ∉ reservedWords

instance (s : List ℕ) : Decidable (ValidName s) := by unfold ValidName; infer_instance

/-- A checked name. -/
def Name := { s : List ℕ // ValidName s }

theorem validName_bytes {s : List ℕ} (h : ValidName s) : ∀ b ∈ s, NameByte b := by
  intro b hb
  obtain ⟨i, hi, rfl⟩ := List.getElem_of_mem hb
  exact h.1.2.2.1 i hi

/-- Bytes special to a path, a URL, HTML, a shell or a terminal: everything outside
`a-z`, `0-9`, `-`. -/
def Special (b : ℕ) : Prop := ¬ NameByte b

theorem name_safe (n : Name) :
    (∀ b ∈ n.1, ¬ Special b) ∧ 47 ∉ n.1 ∧ 92 ∉ n.1 ∧ 46 ∉ n.1 ∧ 0 ∉ n.1 ∧
    n.1 ≠ [] ∧ n.1 ≠ [46] ∧ n.1 ≠ [46, 46] ∧ n.1.head? ≠ some 45 := by
  obtain ⟨s, h⟩ := n
  have hb := validName_bytes h
  have nb : ∀ c, c ∈ s → ¬ NameByte c → False := fun c hc hn => hn (hb c hc)
  refine ⟨fun b hb' hs => hs (hb b hb'), fun h47 => nb _ h47 (by decide),
    fun h92 => nb _ h92 (by decide), fun h46 => nb _ h46 (by decide),
    fun h0 => nb _ h0 (by decide), ?_, ?_, ?_, ?_⟩
  · rintro rfl; have := h.1.1; simp at this
  · rintro rfl; exact nb 46 (by simp) (by decide)
  · rintro rfl; exact nb 46 (by simp) (by decide)
  · intro hh
    have hl : 0 < s.length := by have := h.1.1; omega
    apply h.1.2.2.2.1 hl
    rw [List.head?_eq_getElem?, List.getElem?_eq_getElem hl] at hh
    exact Option.some_injective _ hh

example : ValidName ("david".toList.map Char.toNat) := by decide
example : ¬ ValidName ("admin".toList.map Char.toNat) := by decide
example : ¬ ValidName ("a--b".toList.map Char.toNat) := by decide

end Accounts
