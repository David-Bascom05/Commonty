/-!
The agent's edge (docs/design/agent.md, `app/agent/src/proto.rs`, `server.rs`): what a program on
this computer may have the Commonty app do.

A request arrives as its name on the wire. `parse` is the hard allow-list: the listed requests by
name, nothing else (`proto::parse`; a name not on it is answered "Do this in the Commonty app").
The app's actions are the listed requests served, or an account action (devices, passkeys, the
recovery key, the recovery contact, removing ways in, "Is this you?", members, the PIN and organisations), which only the window reaches.
The state is the lock (the sitting's epoch while unlocked), the programs allowed per service, and
the connections, each opened in a sitting. `edge` is what one request on one connection comes to.

* `edge_never_account`: whatever arrives, the edge never runs an account action.
* `edge_runs_listed`: what it runs is a listed request, of the connection's own service.
* `locked_serves_nothing`: locked, nothing runs.
* `stale_serves_nothing`: a connection from before a lock runs nothing after it.
* `runs_only_allowed`: it runs only for a program allowed for the request's service.
* `risky_asks`: a risky request runs only once the person allowed that very request.
* `lock_clears`: locking leaves no approval and no connection.
* `admit_locked_nothing`, `admit_only_kept`: an Allow kept past the lock (Remembered) comes
  back only into an unlocked sitting, and only for the program and service it was kept for.
* `account_names_refused`: the account actions' own names parse to nothing.
* Levels and switches (docs/design/cli.md), `leveledEdge`: a service switched off serves nothing;
  a program said no to runs nothing; below Ask a request, a read too, runs only for a program
  allowed in the service (never silent access), at Ask only on the run's own Allow (Photos, which
  keeps its grant, is asked once at Ask as below it, and then needs its Allow); at Read
  nothing that changes runs; below All a risky request runs only once confirmed; nothing ever
  reaches an account action.
-/

namespace Agent.Edge

inductive Service where
  | git | files | mail | photos | computers | passwords | recovery
  deriving DecidableEq, Repr

/-- The normalized service operations (`proto::Request`). `git.at` validates
its inner operation before normalization; see `scopedEdge` below. -/
inductive Req where
  | gitRepos | gitList | gitFetch | gitPush | gitLfsUpload | gitLfsDownload
  | gitPublic | gitPrivate | gitDescribe | gitDelete
  | filesList | filesGet | filesPut | filesDelete
  | mailList | mailRead | mailSend
  | photosList | photosGet | photosImport | photosExport | photosAlbums
  | photosAlbumAdd | photosAlbumRemove | photosTrash
  | computersList | computersReach | computersConnect | computersKey | computersSign
  | passwordsFits | passwordsFind | passwordsFill | passwordsCode | passwordsMake | passwordsUsed | passwordsKnown | passwordsKeep | passwordsOpen
  | recoveryList | recoveryThings | recoverySave
  deriving DecidableEq, Repr

def Req.service : Req → Service
  | .gitRepos | .gitList | .gitFetch | .gitPush | .gitLfsUpload | .gitLfsDownload
  | .gitPublic | .gitPrivate | .gitDescribe | .gitDelete => .git
  | .filesList | .filesGet | .filesPut | .filesDelete => .files
  | .mailList | .mailRead | .mailSend => .mail
  | .photosList | .photosGet | .photosImport | .photosExport | .photosAlbums
  | .photosAlbumAdd | .photosAlbumRemove | .photosTrash => .photos
  | .computersList | .computersReach | .computersConnect | .computersKey | .computersSign => .computers
  | .passwordsFits | .passwordsFind | .passwordsFill | .passwordsCode | .passwordsMake | .passwordsUsed | .passwordsKnown | .passwordsKeep | .passwordsOpen => .passwords
  | .recoveryList | .recoveryThings | .recoverySave => .recovery

/-- Asked every time (`Request::risk`); a force-push or a deleted ref inside a push is asked as
the app finds it, by the same rule (`confirmed`), as are exporting the whole library (an export
with nothing chosen) and each thousand originals more. -/
def Req.risky : Req → Bool
  | .gitPublic | .gitDelete | .filesDelete | .mailSend | .photosTrash => true
  | _ => false

/-- The wire names, as `Request::name` and serde have them. -/
def Req.name : Req → String
  | .gitRepos => "git.repos" | .gitList => "git.list" | .gitFetch => "git.fetch"
  | .gitPush => "git.push" | .gitLfsUpload => "git.lfsUpload" | .gitLfsDownload => "git.lfsDownload"
  | .gitPublic => "git.public" | .gitPrivate => "git.private" | .gitDescribe => "git.describe"
  | .gitDelete => "git.delete" | .filesList => "files.list" | .filesGet => "files.get"
  | .filesPut => "files.put" | .filesDelete => "files.delete" | .mailList => "mail.list"
  | .mailRead => "mail.read" | .mailSend => "mail.send"
  | .photosList => "photos.list" | .photosGet => "photos.get" | .photosImport => "photos.import"
  | .photosExport => "photos.export" | .photosAlbums => "photos.albums"
  | .photosAlbumAdd => "photos.albumAdd" | .photosAlbumRemove => "photos.albumRemove"
  | .photosTrash => "photos.trash"
  | .computersList => "computers.list" | .computersReach => "computers.reach"
  | .computersConnect => "computers.connect"
  | .computersKey => "computers.key" | .computersSign => "computers.sign"
  | .passwordsFits => "passwords.fits" | .passwordsFind => "passwords.find" | .passwordsFill => "passwords.fill"
  | .passwordsCode => "passwords.code" | .passwordsMake => "passwords.make" | .passwordsUsed => "passwords.used" | .passwordsKnown => "passwords.known" | .passwordsKeep => "passwords.keep"
  | .passwordsOpen => "passwords.open"
  | .recoveryList => "recovery.list" | .recoveryThings => "recovery.things" | .recoverySave => "recovery.save"

def listed : List Req :=
  [.gitRepos, .gitList, .gitFetch, .gitPush, .gitLfsUpload, .gitLfsDownload, .gitPublic,
   .gitPrivate, .gitDescribe, .gitDelete, .filesList, .filesGet, .filesPut, .filesDelete,
   .mailList, .mailRead, .mailSend, .photosList, .photosGet, .photosImport, .photosExport,
   .photosAlbums, .photosAlbumAdd, .photosAlbumRemove, .photosTrash,
   .computersList, .computersReach, .computersConnect, .computersKey, .computersSign,
   .passwordsFits, .passwordsFind, .passwordsFill, .passwordsCode, .passwordsMake, .passwordsUsed, .passwordsKnown, .passwordsKeep,
   .passwordsOpen, .recoveryList, .recoveryThings, .recoverySave]

/-- The allow-list: a name is a request only if it is one of the listed requests' names. -/
def parse (w : String) : Option Req := listed.find? (fun r => r.name == w)

/-- What only the app's window does. -/
inductive Account where
  | addDevice | revoke | addPasskey | addSecurityKey | setPassword | recoveryKey | removeWay
  | isThisYou | changePin | members | invite | addBox | removeBox | signIn | organisations | recoveryContact
  deriving DecidableEq, Repr

def Account.name : Account → String
  | .addDevice => "approve" | .revoke => "revoke" | .addPasskey => "addPasskey"
  | .addSecurityKey => "addSecurityKey" | .setPassword => "setPassword"
  | .recoveryKey => "recovery" | .removeWay => "manage" | .isThisYou => "isThisYou"
  | .changePin => "changePin" | .members => "admin" | .invite => "invite"
  | .addBox => "addBox" | .removeBox => "removeBox" | .signIn => "signIn"
  | .organisations => "org" | .recoveryContact => "recoveryContact"

def accounts : List Account :=
  [.addDevice, .revoke, .addPasskey, .addSecurityKey, .setPassword, .recoveryKey, .removeWay,
   .isThisYou, .changePin, .members, .invite, .addBox, .removeBox, .signIn, .organisations, .recoveryContact]

/-- Everything the app can do. -/
inductive Action where
  | serve (r : Req)
  | account (a : Account)
  deriving DecidableEq

abbrev Program := Nat

structure Conn where
  program : Program
  service : Service
  /-- the sitting it was opened in -/
  epoch : Nat

structure State where
  /-- the sitting's epoch while unlocked; none while locked -/
  session : Option Nat
  allowed : List (Program × Service)
  conns : List Conn

inductive Outcome where
  | refused
  | ask
  | run (a : Action)

/-- One request on one connection. `confirmed`: the person allowed this very request. -/
def edge (s : State) (c : Conn) (w : String) (confirmed : Bool) : Outcome :=
  match parse w with
  | none => .refused
  | some r =>
    if s.session = some c.epoch ∧ c.service = r.service ∧ (c.program, r.service) ∈ s.allowed then
      if r.risky && !confirmed then .ask else .run (.serve r)
    else .refused

/-- Locking (asked, idle, the window closed, the computer locking): `Gate::lock` and
`Server::locked` (every connection cut). -/
def lock (_s : State) : State := { session := none, allowed := [], conns := [] }

/-- Everything a run tells: the request parsed, the sitting current, the service the
connection's, the program allowed, and a risky request confirmed. -/
theorem edge_spec (s : State) (c : Conn) (w : String) (k : Bool) (a : Action)
    (h : edge s c w k = .run a) :
    ∃ r, parse w = some r ∧ a = .serve r ∧ s.session = some c.epoch ∧ c.service = r.service ∧
      (c.program, r.service) ∈ s.allowed ∧ (r.risky = false ∨ k = true) := by
  unfold edge at h
  split at h
  · exact Outcome.noConfusion h
  · rename_i r hp
    split at h
    · rename_i g
      split at h
      · exact Outcome.noConfusion h
      · rename_i hk
        cases h
        refine ⟨r, hp, rfl, g.1, g.2.1, g.2.2, ?_⟩
        cases hr : r.risky <;> cases k <;> simp_all
    · exact Outcome.noConfusion h

theorem parse_listed (w : String) (r : Req) (h : parse w = some r) : r ∈ listed :=
  List.mem_of_find?_eq_some h

theorem edge_runs_listed (s : State) (c : Conn) (w : String) (k : Bool) (a : Action)
    (h : edge s c w k = .run a) : ∃ r, a = .serve r ∧ r ∈ listed ∧ r.service = c.service := by
  obtain ⟨r, hp, ha, -, hc, -⟩ := edge_spec s c w k a h
  exact ⟨r, ha, parse_listed w r hp, hc.symm⟩

theorem edge_never_account (s : State) (c : Conn) (w : String) (k : Bool) (acc : Account) :
    edge s c w k ≠ .run (.account acc) := by
  intro h
  obtain ⟨r, hr, -⟩ := edge_runs_listed s c w k _ h
  exact Action.noConfusion hr

theorem locked_serves_nothing (s : State) (c : Conn) (w : String) (k : Bool) (a : Action)
    (hl : s.session = none) : edge s c w k ≠ .run a := by
  intro h
  obtain ⟨_, -, -, he, -⟩ := edge_spec s c w k a h
  rw [hl] at he
  cases he

theorem stale_serves_nothing (s : State) (c : Conn) (w : String) (k : Bool) (a : Action)
    (e : Nat) (hs : s.session = some e) (hc : c.epoch ≠ e) : edge s c w k ≠ .run a := by
  intro h
  obtain ⟨_, -, -, he, -⟩ := edge_spec s c w k a h
  rw [hs] at he
  exact hc (Option.some.inj he).symm

theorem runs_only_allowed (s : State) (c : Conn) (w : String) (k : Bool) (r : Req)
    (h : edge s c w k = .run (.serve r)) : (c.program, r.service) ∈ s.allowed := by
  obtain ⟨r', -, ha, -, -, hal, -⟩ := edge_spec s c w k _ h
  cases ha
  exact hal

theorem risky_asks (s : State) (c : Conn) (w : String) (r : Req) (hr : r.risky = true) :
    edge s c w false ≠ .run (.serve r) := by
  intro h
  obtain ⟨r', -, ha, -, -, -, hk⟩ := edge_spec s c w false _ h
  cases ha
  cases hk with
  | inl h' => rw [h'] at hr; exact Bool.noConfusion hr
  | inr h' => exact Bool.noConfusion h'

theorem lock_clears (s : State) :
    (lock s).session = none ∧ (lock s).allowed = [] ∧ (lock s).conns = [] := ⟨rfl, rfl, rfl⟩

/-- Remembered (agent.md): Allows kept past the lock, for programs known by their file.
`Server::handle` reads `Backend::remembered` at a connection's start and, while unlocked,
puts that one program and service into the sitting's approvals; locking still clears those
(`lock_clears`), so the kept list serves nothing by itself. -/
def admit (s : State) (kept : List (Program × Service)) (p : Program) (sv : Service) : State :=
  if s.session.isSome ∧ (p, sv) ∈ kept then { s with allowed := (p, sv) :: s.allowed } else s

theorem admit_locked_nothing (s : State) (kept : List (Program × Service)) (p : Program)
    (sv : Service) (hl : s.session = none) : admit s kept p sv = s := by
  unfold admit
  simp [hl]

theorem admit_only_kept (s : State) (kept : List (Program × Service)) (p : Program)
    (sv : Service) (q : Program × Service) (h : q ∈ (admit s kept p sv).allowed) :
    q ∈ s.allowed ∨ (q = (p, sv) ∧ q ∈ kept ∧ s.session.isSome) := by
  unfold admit at h
  split at h
  · rename_i hc
    rcases List.mem_cons.mp h with he | hm
    · subst he; exact Or.inr ⟨rfl, hc.2, hc.1⟩
    · exact Or.inl hm
  · exact Or.inl h

theorem account_names_refused : ∀ a ∈ accounts, parse a.name = none := by
  decide


/-- `git.at` adds an explicit owner to exactly one Git operation. Owner shape
and the ban on nested wrappers are the Rust parser's `wellFormed` boundary,
covered by the IPC parser tests. The owner is carried to checked ACL lookup;
this model proves that scoping cannot change service, epoch or consent rules. -/
def scopedEdge (s : State) (c : Conn) (inner : String) (wellFormed confirmed : Bool) : Outcome :=
  if wellFormed then
    match parse inner with
    | some r => if r.service = .git then edge s c inner confirmed else .refused
    | none => .refused
  else .refused

theorem scoped_run_is_inner (s : State) (c : Conn) (w : String) (valid k : Bool) (a : Action)
    (h : scopedEdge s c w valid k = .run a) : edge s c w k = .run a := by
  unfold scopedEdge at h
  split at h
  · split at h
    · split at h
      · exact h
      · exact Outcome.noConfusion h
    · exact Outcome.noConfusion h
  · exact Outcome.noConfusion h

theorem scoped_never_account (s : State) (c : Conn) (w : String) (valid k : Bool) (a : Account) :
    scopedEdge s c w valid k ≠ .run (.account a) := by
  intro h
  exact edge_never_account s c w k a (scoped_run_is_inner s c w valid k _ h)

theorem scoped_risky_asks (s : State) (c : Conn) (w : String) (valid : Bool) (r : Req)
    (hr : r.risky = true) : scopedEdge s c w valid false ≠ .run (.serve r) := by
  intro h
  exact risky_asks s c w r hr (scoped_run_is_inner s c w valid false _ h)

theorem scoped_other_service_refused (s : State) (c : Conn) (w : String) (valid k : Bool)
    (r : Req) (hp : parse w = some r) (hr : r.service ≠ .git) :
    scopedEdge s c w valid k = .refused := by
  cases valid <;> simp [scopedEdge, hp, hr]

theorem scoped_locked_serves_nothing (s : State) (c : Conn) (w : String) (valid k : Bool) (a : Action)
    (hl : s.session = none) : scopedEdge s c w valid k ≠ .run a := by
  intro h
  exact locked_serves_nothing s c w k a hl (scoped_run_is_inner s c w valid k a h)


/-! Photos is scoped (photos.md, Programs and services): an Allow carries what the person chose,
read or read and add (`Gate::grant`, `Grant::write`); which photos an album grant reaches is the
app's own query (`photos_agent.rs`), tested there. `grantedEdge` is `edge` within that choice:
`none` is an Allow with nothing chosen, which runs nothing. -/

/-- Photos requests that add or change (`photos_agent.rs`'s `write_ok`). -/
def Req.writes : Req → Bool
  | .photosImport | .photosAlbumAdd | .photosAlbumRemove | .photosTrash => true
  | _ => false

def grantedEdge (s : State) (c : Conn) (w : String) (write : Option Bool) (confirmed : Bool) : Outcome :=
  match parse w with
  | some r =>
    if r.service = .photos then
      match write with
      | none => .refused
      | some wr => if r.writes && !wr then .refused else edge s c w confirmed
    else edge s c w confirmed
  | none => .refused

theorem granted_run_is_edge (s : State) (c : Conn) (w : String) (g : Option Bool) (k : Bool) (a : Action)
    (h : grantedEdge s c w g k = .run a) : edge s c w k = .run a := by
  unfold grantedEdge at h
  split at h
  · split at h
    · split at h
      · exact Outcome.noConfusion h
      · split at h
        · exact Outcome.noConfusion h
        · exact h
    · exact h
  · exact Outcome.noConfusion h

/-- A request that adds or changes photos runs only for a program allowed to add. -/
theorem photos_write_needs_grant (s : State) (c : Conn) (w : String) (k : Bool) (r : Req)
    (hp : parse w = some r) (hs : r.service = .photos) (hw : r.writes = true) :
    grantedEdge s c w (some false) k = .refused := by
  simp [grantedEdge, hp, hs, hw]

/-- Allowed with nothing chosen: no Photos request runs. -/
theorem photos_ungranted_refused (s : State) (c : Conn) (w : String) (k : Bool) (r : Req)
    (hp : parse w = some r) (hs : r.service = .photos) :
    grantedEdge s c w none k = .refused := by
  simp [grantedEdge, hp, hs]

theorem granted_never_account (s : State) (c : Conn) (w : String) (g : Option Bool) (k : Bool) (a : Account) :
    grantedEdge s c w g k ≠ .run (.account a) := by
  intro h
  exact edge_never_account s c w k a (granted_run_is_edge s c w g k _ h)

/-! Levels (docs/design/cli.md): `Server::requests` with `Run`. -/

inductive Level where
  | ask | read | dflt | all
  deriving DecidableEq, Repr

/-- `Request::writes`: what changes anything; an SSH login opens a shell, so it is one. -/
def Req.changes : Req → Bool
  | .gitPush | .gitLfsUpload | .gitPublic | .gitPrivate | .gitDescribe | .gitDelete
  | .filesPut | .filesDelete | .mailSend | .photosImport | .photosAlbumAdd | .photosAlbumRemove
  | .photosTrash | .computersConnect | .computersSign => true
  | _ => false

/-- One request at a level, with the service's switch (`on`, `Backend::service_on`) and the
programs said no to this sitting (`denied`). `thisRun`: at Ask, this run's own Allow; Photos keeps
its grant, so at Ask it is asked once, as below Ask (`Server::may`). A program said no to is
refused at every level; one never allowed is asked, reads too. -/
def leveledEdge (s : State) (denied : List (Program × Service)) (on : Bool) (lv : Level)
    (thisRun : Bool) (c : Conn) (w : String) (confirmed : Bool) : Outcome :=
  match parse w with
  | none => .refused
  | some r =>
    if on = true ∧ s.session = some c.epoch ∧ c.service = r.service then
      if (c.program, r.service) ∈ denied then .refused
      else if lv = .ask ∧ r.service ≠ .photos ∧ thisRun = false then .ask
      else if (lv ≠ .ask ∨ r.service = .photos) ∧ (c.program, r.service) ∉ s.allowed then .ask
      else if r.changes = true ∧ lv = .read then .refused
      else if r.risky = true ∧ confirmed = false ∧ lv ≠ .all then .ask
      else .run (.serve r)
    else .refused

theorem leveled_run_is_listed (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (k : Bool) (a : Action) (h : leveledEdge s d on lv t c w k = .run a) :
    ∃ r, parse w = some r ∧ a = .serve r ∧ on = true ∧ s.session = some c.epoch := by
  unfold leveledEdge at h
  split at h
  · exact Outcome.noConfusion h
  · rename_i r hp
    split at h
    · rename_i g
      repeat' split at h
      all_goals first | exact Outcome.noConfusion h | (cases h; exact ⟨r, hp, rfl, g.1, g.2.1⟩)
    · exact Outcome.noConfusion h

theorem leveled_off_serves_nothing (s : State) (d : List (Program × Service)) (lv : Level) (t : Bool)
    (c : Conn) (w : String) (k : Bool) (a : Action) : leveledEdge s d false lv t c w k ≠ .run a := by
  intro h
  obtain ⟨_, -, -, ho, -⟩ := leveled_run_is_listed s d false lv t c w k a h
  exact Bool.noConfusion ho

theorem leveled_locked_serves_nothing (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (k : Bool) (a : Action) (hl : s.session = none) :
    leveledEdge s d on lv t c w k ≠ .run a := by
  intro h
  obtain ⟨_, -, -, -, he⟩ := leveled_run_is_listed s d on lv t c w k a h
  rw [hl] at he
  cases he

theorem leveled_never_account (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (k : Bool) (acc : Account) :
    leveledEdge s d on lv t c w k ≠ .run (.account acc) := by
  intro h
  obtain ⟨_, -, ha, -⟩ := leveled_run_is_listed s d on lv t c w k _ h
  exact Action.noConfusion ha

/-- Said no to: nothing runs, reads included, at every level. -/
theorem leveled_denied_serves_nothing (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (k : Bool) (r : Req) (hp : parse w = some r)
    (hd : (c.program, r.service) ∈ d) (a : Action) : leveledEdge s d on lv t c w k ≠ .run a := by
  intro h
  unfold leveledEdge at h
  rw [hp] at h
  repeat' split at h
  all_goals first | exact Outcome.noConfusion h | simp_all

/-- Never silent: below Ask, and for Photos at Ask, a request runs, a read too, only for a
program allowed in the service; otherwise at Ask, only on this run's own Allow. -/
theorem leveled_needs_allow (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (k : Bool) (r : Req) (hp : parse w = some r) (a : Action)
    (h : leveledEdge s d on lv t c w k = .run a) :
    ((lv ≠ .ask ∨ r.service = .photos) ∧ (c.program, r.service) ∈ s.allowed) ∨ (lv = .ask ∧ t = true) := by
  refine Classical.byContradiction (fun hn => ?_)
  unfold leveledEdge at h
  rw [hp] at h
  repeat' split at h
  all_goals first | exact Outcome.noConfusion h | (cases lv <;> cases t <;> simp_all)

theorem leveled_read_changes_nothing (s : State) (d : List (Program × Service)) (on t : Bool) (c : Conn)
    (w : String) (k : Bool) (r : Req) (hp : parse w = some r) (hc : r.changes = true) (a : Action) :
    leveledEdge s d on .read t c w k ≠ .run a := by
  intro h
  unfold leveledEdge at h
  rw [hp] at h
  repeat' split at h
  all_goals first | exact Outcome.noConfusion h | simp_all

theorem leveled_risky_asks_below_all (s : State) (d : List (Program × Service)) (on : Bool) (lv : Level)
    (t : Bool) (c : Conn) (w : String) (r : Req) (hp : parse w = some r) (hr : r.risky = true)
    (hlv : lv ≠ .all) (a : Action) : leveledEdge s d on lv t c w false ≠ .run a := by
  intro h
  unfold leveledEdge at h
  rw [hp] at h
  repeat' split at h
  all_goals first | exact Outcome.noConfusion h | simp_all

end Agent.Edge
