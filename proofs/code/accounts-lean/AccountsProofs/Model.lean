import Mathlib

/-! The username rule, copied from `proofs/model/Accounts/Names.lean` (same text, same
names), so the extracted `username::valid` is proved to decide the model's `ValidName`. -/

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

end Accounts
