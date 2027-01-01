//! Adding a device (docs/design/accounts.md, Adding a device). The device
//! already in shows a short code (or reads the new device's), says who is
//! asking and lets them in only when told to; both screens show the same
//! digits (commonty_storage::adding). The new device types no username.
use super::*;
use commonty_app_core::commands::{Adding, ADD_LINK};
use commonty_storage::adding::{self, tv, Ask, Asking, Offer};
use commonty_storage::client::{finish_join_seen, join_mailbox_name, join_mailbox_name_for, JoinWaits};

/// How long a code shown on a signed-in device is good for
pub(super) const CODE_SECS: u64 = 5 * 60;
// a new device waits a little longer: it may have started late in that time,
// and the code's owner is the one who refuses an old one
const WAIT_SECS: u64 = 10 * 60;

const NO_CODE: &str = "No device is showing that code. Check the code, or make a new one on your computer.";
const USED: &str = "Another device has already used this code. Press No on your computer and make a new code.";
const OVER: &str = "You were not let in: the other device said no, or the code ran out. Make a new code and try again.";
const RAN_OUT: &str = "The code ran out. Make a new one and try again.";
const COMPUTERS: &str = "That code is from a new device: type it on a device that is already signed in.";

/// A new device waiting to be let in
pub struct Waiting {
    code: String,
    /// this device shows the code, rather than having taken another's
    mine: bool,
    /// none: asked before the app was last closed, and only the approval is
    /// left to take
    ask: Option<Ask>,
    /// this device's key, opened once when it asked (its PIN typed then), and
    /// dropped with the wait
    device: Arc<HeldKey>,
    name: String,
    offer: Option<Offer>,
    check: Option<String>,
    until: u64,
    /// approved, and what it still waits for at the boxes
    waits: Option<JoinWaits>,
}

impl Waiting {
    pub(super) fn view(&self) -> Joining {
        let (code, qr) = match self.mine {
            true => (self.code.clone(), signin::qr(&self.code)),
            false => (String::new(), Vec::new()),
        };
        Joining {
            name: self.name.clone(),
            code,
            qr,
            check: self.check.clone(),
            approved: self.waits.is_some(),
            waits: self.waits.map(|w| why(w).to_string()),
            kept: false,
        }
    }
}

/// A code this device is showing or has read, and who asked under it
pub struct Offering {
    code: String,
    mine: bool,
    /// the code is a TV's: what it lets in is no device of the account
    tv: bool,
    offer: Offer,
    asking: Option<Asking>,
    check: Option<String>,
    until: u64,
}

impl Offering {
    fn view(&self, state: &str) -> Adding {
        let shows = self.mine && self.asking.is_none() && state == "waiting";
        Adding {
            state: state.into(),
            code: if shows { self.code.clone() } else { String::new() },
            qr: if shows { signin::qr(&format!("{ADD_LINK}{}", self.code)) } else { Vec::new() },
            name: self.asking.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            kind: self.asking.as_ref().map(|a| a.kind.words().to_string()).unwrap_or_default(),
            check: self.check.clone(),
            older: self.asking.as_ref().is_some_and(Asking::older),
            tv: self.tv,
        }
    }

    fn withdraw(&self, mailbox: &dyn PieceStore) {
        if self.tv { tv::withdraw(&self.code, mailbox) } else { adding::withdraw(&self.code, mailbox) }
    }
}

// what an approved device waits for, for the window to say (Joining::waits)
fn why(w: JoinWaits) -> &'static str {
    match w {
        _ if commonty_storage_net::remote::clock_off().is_some() => "clock",
        JoinWaits::Unheard => "unheard",
        JoinWaits::Away if crate::net::network_now().is_none() => "offline",
        JoinWaits::Away => "away",
    }
}

// the join's refusals in words a person can act on
fn plain(e: commonty_storage::Error) -> String {
    let s = e.to_string();
    match () {
        _ if s.contains(adding::TAKEN) => USED.into(),
        _ if s.contains("wrong length") => "That code is not complete: type all of it.".into(),
        _ if s.contains("typo") || s.contains("cannot have") => "That code has a typo: check it and type it again.".into(),
        _ => s,
    }
}

impl Device {
    fn waiting<T>(&self, f: impl FnOnce(&mut Waiting) -> T) -> Result<T, String> {
        match &mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()) {
            Pending::Joining(w) => Ok(f(w)),
            _ => Err("this device is not joining".into()),
        }
    }

    fn pending_now(&self) -> Step {
        Step { joining: self.pending_view().1, ..Step::default() }
    }

    /// A join asked before the app was last closed, until this device's key is
    /// opened to go on with it
    pub(super) fn kept_join(&self) -> Option<Joining> {
        let b = self.bound().filter(|b| b.joining && !b.username.is_empty())?;
        (!self.set_up() && self.signin_dir().join("joining").exists()).then(|| Joining {
            name: b.username,
            code: String::new(),
            qr: Vec::new(),
            check: None,
            approved: false,
            waits: None,
            kept: true,
        })
    }

    // when a join asked before the app was last closed is given up
    fn kept_until(&self) -> u64 {
        let asked = std::fs::metadata(self.signin_dir().join("joining")).and_then(|m| m.modified()).ok();
        let asked = asked.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
        asked.saturating_add(WAIT_SECS)
    }

    // the key a new device asks with: another than one a join ended with
    fn joining_key(&self, p: &Option<Zeroizing<String>>) -> Result<HeldKey, String> {
        let over = self.dir.join(signin::JOIN_OVER);
        if self.again.load(std::sync::atomic::Ordering::SeqCst) || !over.exists() {
            return self.device_key(p);
        }
        self.store.presence("Commonty: confirm it is you").map_err(|e| format!("not confirmed: {e}"))?;
        let key = HeldKey::make(self.store.as_ref(), crate::devkey::DEVICE_KEY, pin(p))?;
        std::fs::remove_file(over).map_err(|e| e.to_string())?;
        Ok(key)
    }

    // the account a name is, and the storage owner its files are under
    fn whose(st: &State, name: &str) -> Result<(Key, Key), String> {
        let account = st.member_named(name).ok_or("there is no account by that name")?;
        let i = rules::find(&st.signin, &account).ok_or("that account has no ways in yet")?;
        Ok((account, st.signin.accounts[i].storage))
    }

    // the new device's own signature for the users service, left beside its
    // request for the approving device to send
    fn post_way(&self, device: &HeldKey, mailbox: &dyn PieceStore, account: &Key) -> Result<(), String> {
        let w = Way { key: device.public(), kind: DEVICE };
        let name = format!("{}.way", join_mailbox_name(&self.signin_dir()).map_err(|e| e.to_string())?);
        let proof = device.sign(&way_bytes(&self.users()?.owner(), account, &w));
        match mailbox.put(&name, &proof) {
            Err(e) if mailbox.get(&name).map_or(true, |b| b != proof) => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    pub(super) fn keep_joining(&self, name: &str, account: Option<&Key>) -> Result<(), String> {
        self.keep_bound(&Bound {
            username: name.to_string(),
            account: account.map(hex::encode).unwrap_or_default(),
            joining: true,
            guest: false,
        })
    }

    // a new device of an account asks to be let in: with a signed-in
    // device's code, with its own, or with its own and the username typed
    // (what an older app on the other device needs)
    pub(super) fn add(&self, code: Option<&str>, named: Option<&str>, p: &Option<Zeroizing<String>>) -> Result<Step, String> {
        let code = code.map(|c| c.trim().to_ascii_uppercase());
        if let Some(c) = &code {
            commonty_storage::client::parse_join_code(c).map_err(plain)?;
            if !adding::is_short_code(c) {
                return Err(COMPUTERS.into());
            }
        }
        let users = self.users()?;
        let device = Arc::new(self.joining_key(p)?);
        let st = self.state_for_sign_in(device.clone())?;
        let mailbox = self.mailbox(users, device.clone());
        let offer = match &code {
            Some(c) => Some(adding::read_offer(c, &mailbox).map_err(plain)?.ok_or(NO_CODE)?),
            None => None,
        };
        let name = offer.as_ref().map(|o| o.name.as_str()).or(named);
        let account = match name {
            Some(n) => {
                let (account, storage) = Self::whose(&st, n)?;
                if offer.as_ref().is_some_and(|o| o.owner != storage) {
                    return Err("the code names an account the users log does not agree with: refused".into());
                }
                Some(account)
            }
            None => None,
        };
        // set up again after a forgotten PIN: only ever this device's account
        let again = self.again.load(std::sync::atomic::Ordering::SeqCst);
        if let (true, Some(n), Some(b)) = (again, name, self.bound()) {
            if !n.eq_ignore_ascii_case(&b.username) {
                return Err(format!("this device is {}'s: use a code from that account", b.username));
            }
        }
        let (ask, shown) = adding::ask(
            &self.signin_dir(),
            code.as_deref(),
            &signin::device_name(),
            signin::device_kind(),
            device.as_ref(),
            &mailbox,
        )
        .map_err(plain)?;
        if let Some(account) = &account {
            self.post_way(&device, &mailbox, account)?;
        }
        let name = name.unwrap_or_default().to_string();
        self.keep_joining(&name, account.as_ref())?;
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::Joining(Box::new(Waiting {
            code: shown,
            mine: code.is_none(),
            ask: Some(ask),
            device,
            name,
            offer,
            check: None,
            until: now() + WAIT_SECS,
            waits: None,
        }));
        Ok(self.pending_now())
    }

    pub(super) fn join(&self, name: &str, p: &Option<Zeroizing<String>>) -> Result<Step, String> {
        self.add(None, Some(name), p)
    }

    pub(super) fn stop_joining(&self) -> Result<Step, String> {
        let had = std::mem::replace(&mut *self.pending.lock().unwrap_or_else(|e| e.into_inner()), Pending::None);
        if let Pending::Joining(w) = had {
            if let Ok(users) = self.users() {
                // out of reach, the mailbox forgets it on its own
                if w.mine {
                    adding::withdraw(&w.code, &Mailbox(users));
                } else {
                    adding::take_back(&w.code, &self.mailbox(users, w.device.clone()));
                }
            }
        }
        let _ = std::fs::remove_file(self.signin_dir().join("joining"));
        if !self.again.load(std::sync::atomic::Ordering::SeqCst) && !self.set_up() && self.bound().is_some_and(|b| b.joining) {
            std::fs::write(self.dir.join(signin::JOIN_OVER), b"").map_err(|e| e.to_string())?;
            std::fs::remove_file(self.dir.join(signin::BOUND)).map_err(|e| e.to_string())?;
            *self.bound_kept.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        Ok(Step::default())
    }

    // whether a device already in approved it: if so, signed in. Each call
    // takes the exchange as far as what is in the mailbox allows
    pub(super) fn poll(&self, p: &Option<Zeroizing<String>>) -> Result<Step, String> {
        let again = self.again.load(std::sync::atomic::Ordering::SeqCst);
        let b = self.bound().filter(|b| b.joining || again).ok_or("this device is not joining")?;
        let users = self.users()?;
        let device = match self.waiting(|w| w.device.clone()) {
            Ok(held) => held,
            // the app was closed meanwhile: its key opened once more, and held
            Err(_) => {
                let held = Arc::new(self.device_key(p)?);
                *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::Joining(Box::new(Waiting {
                    code: String::new(),
                    mine: false,
                    ask: None,
                    device: held.clone(),
                    name: b.username.clone(),
                    offer: None,
                    check: None,
                    until: self.kept_until(),
                    waits: None,
                }));
                held
            }
        };
        let transport = device.transport_secret();
        let mailbox = self.mailbox(users, device.clone());
        // nothing kept from before the app restarted: the answer alone is looked for
        let (code, mut offer, had_check, until) = self
            .waiting(|w| (w.ask.is_some().then(|| w.code.clone()), w.offer.clone(), w.check.is_some(), w.until))?;
        let mut name = b.username.clone();
        let mut account = b.key();
        let mut storage = None;
        let mut gone = false;
        if let Some(code) = &code {
            let seen = adding::read_offer(code, &mailbox).map_err(plain)?;
            gone = offer.is_some() && seen.is_none();
            if offer.is_none() {
                if let Some(o) = seen {
                    let st = self.state_for_sign_in(device.clone())?;
                    let (a, s) = Self::whose(&st, &o.name)?;
                    if o.owner != s || (!name.is_empty() && !o.name.eq_ignore_ascii_case(&name)) {
                        return Err("another account answered this code: refused".into());
                    }
                    self.post_way(&device, &mailbox, &a)?;
                    (name, account) = (o.name.clone(), Some(a));
                    self.keep_joining(&name, account.as_ref())?;
                    self.waiting(|w| (w.name, w.offer) = (o.name.clone(), Some(o.clone())))?;
                    offer = Some(o);
                }
            }
            if let (Some(o), false) = (&offer, had_check) {
                let check = self.waiting(|w| w.ask.as_ref().map_or(Ok(None), |a| adding::answer(a, o, &mailbox)))?.map_err(plain)?;
                self.waiting(|w| w.check = check)?;
            }
            storage = offer.as_ref().map(|o| o.owner);
        }
        if storage.is_none() && !name.is_empty() {
            let st = self.state_for_sign_in(device.clone())?;
            (account, storage) = Self::whose(&st, &name).map(|(a, s)| (Some(a), Some(s)))?;
        }
        let connect = |r: &BoxRec, a: Access| reach(r, &a);
        let mut seen = None;
        let done = finish_join_seen(&self.signin_dir(), device, &mailbox, &connect, storage, &mut seen);
        self.waiting(|w| w.waits = seen)?;
        match done {
            // an approval is only taken once we know whose it must be
            Ok((client, fingerprint, spent)) => {
                let account = account.ok_or("the approval came without its account: start again")?;
                let bound = Bound { username: name, account: hex::encode(account), joining: false, guest: false };
                checkpoint("joined")?;
                // in from here on, whenever the app is closed: nothing asks
                // the network before it
                if !again {
                    self.keep_bound(&bound)?;
                }
                checkpoint("bound")?;
                std::thread::spawn(move || spent.clear(&mailbox));
                self.signed_in(client, bound, transport)?;
                *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Pending::None;
                // what the others wrote comes behind the page, however long it takes
                self.sync_soon();
                Ok(Step { done: true, fingerprint: Some(fingerprint), ..Step::default() })
            }
            // let in already: it has all the time the boxes take
            Err(commonty_storage::Error::Refused(_)) if seen.is_some() => Ok(self.pending_now()),
            Err(commonty_storage::Error::Refused(_)) if now() > until => {
                self.stop_joining()?;
                Err(RAN_OUT.into())
            }
            Err(commonty_storage::Error::Refused(_)) if gone => {
                self.stop_joining()?;
                Err(OVER.into())
            }
            Err(commonty_storage::Error::Refused(_)) => Ok(self.pending_now()),
            Err(e) => Err(e.to_string()),
        }
    }

    // the approving side

    fn approvers_mailbox(&self, users: &Arc<Users>, me: &Arc<dyn DeviceKey>) -> Arc<dyn PieceStore> {
        Arc::new(self.mailbox(users.clone(), me.clone()))
    }

    fn keep_offering(&self, o: Offering) -> Step {
        let step = Step { adding: Some(o.view(if o.asking.is_some() { "asking" } else { "waiting" })), ..Step::default() };
        *self.offering.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
        step
    }

    fn my_offer(&self, name: &str) -> Result<Offer, String> {
        let owner = self.with_client(|c| Ok(c.owner()))?;
        Ok(Offer { name: name.to_string(), owner })
    }

    // the account named in the offer is checked against the log by the new
    // device, so a device that cannot add must not offer
    pub(super) fn offer(&self, users: &Arc<Users>, account: &Key, name: &str, me: &Arc<dyn DeviceKey>) -> Result<Step, String> {
        let st = self.fresh_state()?;
        if rules::find(&st.signin, account).is_none() {
            return Err("this account has no ways in yet".into());
        }
        self.deny(users, me);
        let offer = self.my_offer(name)?;
        let code = adding::new_short_code().map_err(|e| e.to_string())?;
        adding::post_offer(&code, &offer, self.approvers_mailbox(users, me).as_ref()).map_err(plain)?;
        Ok(self.keep_offering(Offering { code, mine: true, tv: false, offer, asking: None, check: None, until: now() + CODE_SECS }))
    }

    pub(super) fn read_code(
        &self,
        users: &Arc<Users>,
        name: &str,
        me: &Arc<dyn DeviceKey>,
        code: &str,
    ) -> Result<Step, String> {
        let code = code.trim().to_ascii_uppercase();
        commonty_storage::client::parse_join_code(&code).map_err(plain)?;
        let mailbox = self.approvers_mailbox(users, me);
        // of the codes a device to let in shows, only a TV's is short
        if adding::is_short_code(&code) {
            let asking = tv::look(&code, mailbox.as_ref())
                .map_err(plain)?
                .ok_or("That is a signed-in device's code: type or scan it on the new device. If a TV shows it, make a new one there.")?;
            self.deny(users, me);
            let offer = self.my_offer(name)?;
            tv::post_offer(&code, &offer, mailbox.as_ref()).map_err(plain)?;
            tv::challenge(&code, &asking, mailbox.as_ref()).map_err(plain)?;
            return Ok(self.keep_offering(Offering { code, mine: false, tv: true, offer, asking: Some(asking), check: None, until: now() + CODE_SECS }));
        }
        self.deny(users, me);
        let asking = adding::look(&code, mailbox.as_ref())
            .map_err(plain)?
            .ok_or("No device is waiting with that code. Check the code on the new device.")?;
        let offer = self.my_offer(name)?;
        adding::post_offer(&code, &offer, mailbox.as_ref()).map_err(plain)?;
        adding::challenge(&code, &asking, mailbox.as_ref()).map_err(plain)?;
        Ok(self.keep_offering(Offering { code, mine: false, tv: false, offer, asking: Some(asking), check: None, until: now() + CODE_SECS }))
    }

    pub(super) fn watch(&self, users: &Arc<Users>, me: &Arc<dyn DeviceKey>) -> Result<Step, String> {
        let mut o = self
            .offering
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or("no code is showing: make a new one")?;
        let mailbox = self.approvers_mailbox(users, me);
        if now() >= o.until {
            o.withdraw(mailbox.as_ref());
            return Ok(Step { adding: Some(o.view("expired")), ..Step::default() });
        }
        let state = match Self::look_again(&mut o, mailbox.as_ref()) {
            Ok(state) => state,
            // out of reach for now: the code stays, and is looked at again
            Err(e) => {
                self.keep_offering(o);
                return Err(plain(e));
            }
        };
        let step = Step { adding: Some(o.view(state)), ..Step::default() };
        *self.offering.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
        Ok(step)
    }

    fn look_again(o: &mut Offering, mailbox: &dyn PieceStore) -> Result<&'static str, commonty_storage::Error> {
        if let (true, Some(asking)) = (o.tv, &o.asking) {
            if o.check.is_none() {
                o.check = tv::check(&o.code, asking, &o.offer, mailbox)?;
            }
            return Ok(if o.check.is_some() { "ready" } else { "asking" });
        }
        let way = format!("{}.way", join_mailbox_name_for(&o.code)?);
        if o.asking.is_none() {
            let Some(asking) = adding::look(&o.code, mailbox)? else { return Ok("waiting") };
            // a request with neither a number's promise nor a way yet is
            // still being written; a code shown here only reaches new apps
            if asking.older() && (o.mine || !mailbox.exists(&way)?) {
                return Ok("waiting");
            }
            adding::challenge(&o.code, &asking, mailbox)?;
            o.asking = Some(asking);
        }
        let Some(asking) = &o.asking else { return Ok("waiting") };
        if o.check.is_none() {
            o.check = adding::check(&o.code, asking, &o.offer, mailbox)?;
        }
        let compared = o.check.is_some() || asking.older();
        Ok(if compared && mailbox.exists(&way)? { "ready" } else { "asking" })
    }

    pub(super) fn allow(&self, users: &Arc<Users>, account: &Key, me: &Arc<dyn DeviceKey>) -> Result<Step, String> {
        let step = self.watch(users, me)?;
        if step.adding.as_ref().is_none_or(|a| a.state != "ready") {
            return match step.adding {
                Some(a) if a.state == "expired" => Err(RAN_OUT.into()),
                _ => Err("the new device is not ready to be let in".into()),
            };
        }
        let o = self.offering.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("no device is waiting")?;
        if o.tv {
            return self.let_tv_in(users, account, me, o);
        }
        let only = o.asking.as_ref().map(|a| a.sign).ok_or("no device is waiting")?;
        let mut adding = o.view("added");
        let mut done = self.let_in(users, account, me, &o.code, Some(only))?;
        adding.check = o.check;
        done.adding = Some(adding);
        Ok(done)
    }

    pub(super) fn deny(&self, users: &Arc<Users>, me: &Arc<dyn DeviceKey>) -> Step {
        if let Some(o) = self.offering.lock().unwrap_or_else(|e| e.into_inner()).take() {
            o.withdraw(self.approvers_mailbox(users, me).as_ref());
        }
        Step::default()
    }

    // a TV is let in: it gets its letter, and its record is kept. What it may
    // play goes to the boxes after the next sync (tvs.rs)
    fn let_tv_in(&self, users: &Arc<Users>, account: &Key, me: &Arc<dyn DeviceKey>, o: Offering) -> Result<Step, String> {
        let asking = o.asking.as_ref().ok_or("no TV is waiting")?;
        let given = [("movies".to_string(), serde_json::json!("all"))].into();
        let record = self.tv_record(account, asking.sign, &asking.name, given)?;
        let letter = self.tv_letter(&o.offer.name, &record)?;
        if let Err(e) = tv::let_in(&o.code, asking, &o.offer, &letter, self.approvers_mailbox(users, me).as_ref()) {
            // still shown, to be approved or not
            self.keep_offering(o);
            return Err(plain(e));
        }
        self.keep_tv(&record)?;
        self.sync_soon();
        Ok(Step { adding: Some(o.view("added")), done: true, ..Step::default() })
    }

    // the decision: the device under `code` is added at the boxes and at the
    // users service; with `only`, no other than the one shown
    pub(super) fn let_in(
        &self,
        users: &Arc<Users>,
        account: &Key,
        me: &Arc<dyn DeviceKey>,
        code: &str,
        only: Option<Key>,
    ) -> Result<Step, String> {
        let mailbox = self.approvers_mailbox(users, me);
        let jname = join_mailbox_name_for(code).map_err(plain)?;
        let proof = mailbox.get(&format!("{jname}.way")).map_err(|_| "no device is waiting with that code")?;
        let approved = self.with_client_mut(|c| {
            c.approve_only(code, Some(mailbox.clone()), only).map_err(|e| e.to_string())
        })?;
        self.devices_changed();
        // the users Worker's step: sent now, or with it out of reach kept
        // here and sent once it is back
        let w = Way { key: approved.sign, kind: DEVICE };
        let st = self.fresh_state()?;
        let step = users.add_way_proven_signed(&st, account, &Speak(me.as_ref()), w, hex::encode(proof));
        match users.send_signed(&step) {
            Ok(()) => {}
            Err(e) if Users::unreachable(&e) => self.queue_users_step(step)?,
            Err(e) => return Err(format!("{} can open the files, but the users service did not take it: {e}", approved.name)),
        }
        Ok(Step { fingerprint: Some(approved.fingerprint), done: true, ..Step::default() })
    }
}

// used by the end-to-end tests, which run on Linux and Mac only (lib.rs)
#[cfg(all(test, unix))]
impl Device {
    /// the codes this device holds or waits on, run out
    pub(crate) fn test_expire_codes(&self) {
        if let Some(o) = self.offering.lock().unwrap().as_mut() {
            o.until = 0;
        }
        let _ = self.waiting(|w| w.until = 0);
    }
}
