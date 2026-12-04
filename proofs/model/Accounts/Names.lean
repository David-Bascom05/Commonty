import Mathlib

/-!
accounts.md "What is proved", item 2: a name is only a name.

`ValidName` (new names) and `StandingName` (names in the log) are the username rules as `accounts-core`'s
`username::valid` and `username::standing` check them (the Aeneas
proofs in `proofs/code/accounts-lean` show the Rust function decides exactly this predicate, on the
same byte list). A `Name` is a byte list with its proof; everything that puts a name into a
path, a page or a command takes a `Name`, so nothing unchecked reaches them.

* `validName_bytes`: every byte of a valid name is `a-z`, `0-9` or `-`.
* `validName_no_stem`: no new name holds a stem (`commonty`, `admin`, `support`, `security`,
  `official`) anywhere, a digit standing for the letter it looks like (`Looks`); so `c0mmonty`,
  `adm1n` and `admin2` are refused, and so are innocent names like `badminton`, by choice.
* `ValidName` binds new names; the log keeps `StandingName`, the looser rule of the first claims
  (`ValidName.standing`), so a word reserved or a stem added later never stops a replay.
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
   "public", "private", "me", "self",
   "notices", "notice", "info", "contact", "hello", "billing", "verify", "verification",
   "mailer-daemon", "mailer", "daemon", "bounce", "bounces", "news", "newsletter", "updates",
   "update", "official", "team-commonty", "ops"]

def reservedWords : List (List ℕ) := reservedStrings.map fun w => w.toList.map Char.toNat

/-- The words reserved since the first claims (`username::RESERVED_BEFORE`): a name in the log
needs only to avoid these. -/
def reservedBefore : List (List ℕ) := reservedWords.take 76

/-- Name byte `b` may stand for stem byte `c` (`username::looks`): itself, or a digit for the
letter it looks like (0 o, 1 i or l, 3 e, 4 a, 5 s, 7 t). -/
def Looks (b c : ℕ) : Prop :=
  b = c ∨ (b = 48 ∧ c = 111) ∨ (b = 49 ∧ (c = 105 ∨ c = 108)) ∨ (b = 51 ∧ c = 101) ∨
    (b = 52 ∧ c = 97) ∨ (b = 53 ∧ c = 115) ∨ (b = 55 ∧ c = 116)

instance (b c : ℕ) : Decidable (Looks b c) := by unfold Looks; infer_instance

/-- The stems, in `username::stem_is` order: no new name holds one anywhere. -/
def stemStrings : List String := ["commonty", "admin", "support", "security", "official"]

def stems : List (List ℕ) := stemStrings.map fun w => w.toList.map Char.toNat

/-- `t` can be read in `s` from byte `k` on. -/
def StemAt (s t : List ℕ) (k : ℕ) : Prop :=
  t.length + k ≤ s.length ∧ ∀ i < t.length, Looks (s.getD (i + k) 0) (t.getD i 0)

instance (s t : List ℕ) (k : ℕ) : Decidable (StemAt s t k) := by unfold StemAt; infer_instance

def HasStem (s : List ℕ) : Prop := ∃ t ∈ stems, ∃ k < s.length + 1, StemAt s t k

instance (s : List ℕ) : Decidable (HasStem s) := by unfold HasStem; infer_instance

/-- The rule for a new name: a claim, a rename or a hold. -/
def ValidName (s : List ℕ) : Prop := WellFormed s ∧ s ∉ reservedWords ∧ ¬ HasStem s

/-- The rule a name in the log keeps: the rule of the first claims, so a word reserved later never
stops a log from replaying. -/
def StandingName (s : List ℕ) : Prop := WellFormed s ∧ s ∉ reservedBefore

instance (s : List ℕ) : Decidable (StandingName s) := by unfold StandingName; infer_instance

theorem ValidName.standing {s : List ℕ} (h : ValidName s) : StandingName s :=
  ⟨h.1, fun hm => h.2.1 (List.mem_of_mem_take hm)⟩

instance (s : List ℕ) : Decidable (ValidName s) := by unfold ValidName; infer_instance

/-- A checked name: one the log may hold. -/
def Name := { s : List ℕ // StandingName s }

theorem validName_bytes {s : List ℕ} (h : StandingName s) : ∀ b ∈ s, NameByte b := by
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

theorem validName_no_stem {s : List ℕ} (h : ValidName s) :
    ∀ t ∈ stems, ∀ k, ¬ StemAt s t k :=
  fun t ht k hk => h.2.2 ⟨t, ht, k, by have := hk.1; omega, hk⟩

example : ValidName ("david".toList.map Char.toNat) := by decide
example : ValidName ("lingyun".toList.map Char.toNat) := by decide
example : ValidName ("sam".toList.map Char.toNat) := by decide
example : ¬ ValidName ("commonty-support".toList.map Char.toNat) := by decide
example : ¬ ValidName ("admin2".toList.map Char.toNat) := by decide
example : ¬ ValidName ("security-team".toList.map Char.toNat) := by decide
example : ¬ ValidName ("c0mmonty".toList.map Char.toNat) := by decide
example : ¬ ValidName ("0fficial".toList.map Char.toNat) := by decide
example : ¬ ValidName ("notices".toList.map Char.toNat) := by decide
example : ¬ ValidName ("mailer-daemon".toList.map Char.toNat) := by decide
example : ¬ ValidName ("badminton".toList.map Char.toNat) := by decide
example : ¬ ValidName ("adm1n".toList.map Char.toNat) := by decide
example : ¬ ValidName ("secur1ty".toList.map Char.toNat) := by decide
example : ¬ ValidName ("5upport".toList.map Char.toNat) := by decide
example : ¬ ValidName ("c0mm0nty".toList.map Char.toNat) := by decide
example : ¬ ValidName ("0ff1c1al".toList.map Char.toNat) := by decide
example : StandingName ("c0mmonty".toList.map Char.toNat) := by decide
example : StandingName ("notices".toList.map Char.toNat) := by decide
example : ¬ StandingName ("admin".toList.map Char.toNat) := by decide
example : ¬ ValidName ("admin".toList.map Char.toNat) := by decide
example : ¬ ValidName ("a--b".toList.map Char.toNat) := by decide

end Accounts
