import Mathlib

/-! The username rule, copied from `proofs/storage/Accounts/Names.lean` (same text, same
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
   "public", "private", "me", "self"]

def reservedWords : List (List ℕ) := reservedStrings.map fun w => w.toList.map Char.toNat

def ValidName (s : List ℕ) : Prop := WellFormed s ∧ s ∉ reservedWords

instance (s : List ℕ) : Decidable (ValidName s) := by unfold ValidName; infer_instance

end Accounts
