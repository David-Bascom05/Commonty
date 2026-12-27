import re
C="core/records/core/src/replica.rs"; R="core/records/rules/src/lib.rs"; St="core/records/store/src/store.rs"; J="core/records/store/src/rejoin.rs"; A="core/records/store/src/app.rs"; K="core/records/store/src/seal.rs"
M=[
("01-bounded",A,"let mut bounded = before > after;","let mut bounded = !before.is_empty();"),
("01-zeros",A,"let before = &before[..before.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1)];",""),
("02-leave-sent",R,"least(l.ends, most(l.sent, least(l.whole, gone)))","least(l.ends, l.sent)"),
("02-part-own-name",J,"op.member = part(&old.log, &self.replica.log, from);","op.member = self.replica.log.to_vec();"),
("03-upto-fork",C,"Some(fork) if *log != self.log &&","Some(fork) if false && *log != self.log &&"),
("03-seen-last",C,"floor.chain(last).filter","{ let _ = &last; floor }.filter"),
("04-silent-counter",J,"unsure.retain(|o| o.kind != Kind::Counter || o.value.as_deref() != Some(&[0; 8]));","unsure.retain(|o| o.kind != Kind::Counter);"),
("05-keep-writing",St,"        store.keep_writing();\n        store.finish_recovery()?;","        store.finish_recovery()?;"),
("06-sure",R,"sure: l.whole >= gone","sure: true"),
("06-counted-and",J,"self.switch(counted && left.sure, there)","self.switch(counted, there)"),
("07-time",J,"self.write_again(some.to_vec())?;","self.write(some.to_vec(), 0)?;"),
("08-next-in-use",J,"Ok(log) if log != self.replica.log => log,","Ok(log) => log,"),
("08-finish-switch",St,"        store.finish_switch()?;\n",""),
("08-both",None,[(J,"Ok(log) if log != self.replica.log => log,","Ok(log) => log,"),(St,"        store.finish_switch()?;\n","")],None),
("09-keep-new-journal",J,"        self.replica.keep().map_err(Error::Refused)\n    }\n}","        Ok(())\n    }\n}"),
("10-stands",C,"            if !stands {","            if false && !stands {"),
("10-edit-log",A,"        let log = store.log();\n        let needed","        let log = self.log;\n        let needed"),
("11-kept-as",St,"if older.is_empty() && gone.is_empty() || !self.kept_as(b, &mine, cp.id())? {","if older.is_empty() && gone.is_empty() {"),
("11-believed-top",St,"            if self.believed(b, log, name)? {","            if self.believed(b, log, name)? || true {"),
("12-rewrite-restores",C,"                    self.held.extend(mine);\n",""),
("12-rewrite-ack",C,"                    self.ack = ack;\n                    self.refold();","                    self.refold();"),
("14-all",None,[(R,"add_seen(n.saturating_add(1), seen).saturating_add(more)","add_seen(n.saturating_add(1), seen).saturating_add(more - more)"),(C,"self.access.removed().count() + forked","self.access.removed().count() + forked * 0")],None),
("16-count-both",None,[(C,"h.batch.ack == Some(id) && self.saw_under(&h.batch, cp))?","h.batch.ack == Some(id))?"),(C," && b.ack == base.id && self.saw_under(&b, &base.checkpoint))"," && b.ack == base.id)")],None),
("16-newcomer-says",None,[(C," && b.ack == base.id && self.saw_under(&b, &base.checkpoint))"," && b.ack == base.id)"),(C,"            batch.ack = None;\n","")],None),
("19-all",None,[(St,"        self.replica.keep().map_err(Error::Refused)?;\n        // its own only",       "        // its own only"),(C,"            self.broken = true;\n            return;\n        }\n        // none where","            self.broken = true;\n        }\n        // none where"),(C,"self.broken() || (self.loose &&","self.broken() || (false && self.loose &&")],None),
("20-all",None,[(St,"        if nothing || !self.listed()","        if nothing && false || !self.listed()"),(St,"if total <= have && self.replica.settled().is_some() {","if total <= have {")],None),
("23-all",None,[(C,"        if !cells.iter().any(|(k, v)| &*k.field == DELETED","        if true || !cells.iter().any(|(k, v)| &*k.field == DELETED"),(C,"[Some(&self.base.checkpoint), self.candidate.as_ref().map(|c| &c.1)].into_iter().flatten().any(","[Some(&self.base.checkpoint), None].into_iter().flatten().any("),(C,"                Kind::Both => values.iter().collect(),\n",""),(C,"_ if others => Vec::new(),","_ if others && false => Vec::new(),")],None),
("23-values",None,[(C,"[Some(&self.base.checkpoint), self.candidate.as_ref().map(|c| &c.1)].into_iter().flatten().any(","[Some(&self.base.checkpoint), None].into_iter().flatten().any("),(C,"                Kind::Both => values.iter().collect(),\n",""),(C,"_ if others => Vec::new(),","_ if others && false => Vec::new(),")],None),
("08-switch-both",None,[(J,"Ok(log) if log != self.replica.log => log,","Ok(log) => log,"),(St,"        store.finish_switch()?;\n","")],None),
("13-all",None,[(A,"let synced = store.replica.keep().is_ok();","let synced = true;"),(A,"        if store.replica.keep().is_err() {\n            return;\n        }\n",""),(A,"w.raw(&commonty_records::hash(&ends));","")],None),
("13-both-unsynced",None,[(A,"let synced = store.replica.keep().is_ok();","let synced = true;"),(A,"        if store.replica.keep().is_err() {\n            return;\n        }\n","")],None),
("13-save-unsynced",A,"let synced = store.replica.keep().is_ok();","let synced = true;"),
("13-add-unsynced",A,"        if store.replica.keep().is_err() {\n            return;\n        }\n",""),
("13-stamp-length",A,"w.raw(&commonty_records::hash(&ends));",""),
("14-more-steps",R,"add_seen(n.saturating_add(1), seen).saturating_add(more)","add_seen(n.saturating_add(1), seen).saturating_add(more - more)"),
("14-forks-unnumbered",C,"self.access.removed().count() + forked","self.access.removed().count() + forked * 0"),
("15-page-read-back",St,"            if self.gives_page(b, hash)? {\n                continue;","            if true || self.gives_page(b, hash)? {\n                continue;"),
("16-settle-blind",C,"h.batch.ack == Some(id) && self.saw_under(&h.batch, cp))?","h.batch.ack == Some(id))?"),
("16-agreed-blind",C," && b.ack == base.id && self.saw_under(&b, &base.checkpoint))"," && b.ack == base.id)"),
("16-says-blind",C,"            batch.ack = None;\n",""),
("17-blind-replace",C,"if op.replaces.iter().any(blind) {","if false && op.replaces.iter().any(blind) {"),
("18-claimed",C,".max(claimed).max(self.access.named(&self.log))",".max(claimed * 0).max(self.access.named(&self.log))"),
("19-push-keep",St,"        self.replica.keep().map_err(Error::Refused)?;\n        // its own only",       "        // its own only"),
("19-rewrite-goes-on",C,"            self.broken = true;\n            return;\n        }\n        // none where","            self.broken = true;\n        }\n        // none where"),
("19-loose-write",C,"self.broken() || (self.loose &&","self.broken() || (false && self.loose &&"),
("20-of-nothing",St,"        if nothing || !self.listed()","        if nothing && false || !self.listed()"),
("20-pull-nothing",St,"if total <= have && self.replica.settled().is_some() {","if total <= have {"),
("21-claims-count",R,"least(seen[i].seen, seen[i].upto)","{ let _ = seen[i].upto; seen[i].seen }"),
("22-forged-count",C,"if op.kind == Kind::Counter && op.member != log &&","if false && op.kind == Kind::Counter && op.member != log &&"),
("23-mark-alone",C,"        if !cells.iter().any(|(k, v)| &*k.field == DELETED","        if true || !cells.iter().any(|(k, v)| &*k.field == DELETED"),
("23-base-only",C,"[Some(&self.base.checkpoint), self.candidate.as_ref().map(|c| &c.1)].into_iter().flatten().any(","[Some(&self.base.checkpoint), None].into_iter().flatten().any("),
("23-both-one",C,"                Kind::Both => values.iter().collect(),\n",""),
("23-others-count",C,"_ if others => Vec::new(),","_ if others && false => Vec::new(),"),
("23-same-edit",A,"back.retain(|b| b.field == DELETED ||","back.retain(|b| true || b.field == DELETED ||"),
("24-no-check",St,"let check = last.is_some_and(|last| now.abs_diff(last) >= CHECK_MS);","let check = last.is_some_and(|last| now.abs_diff(last) >= CHECK_MS) && false;"),
("25-follow-first",St,"                        return self.follow_first(b, number);","                        return Ok(());"),
("25-other-end",St,"if crate::chain::Link::decode(&plain).is_some_and(|l| l.prev != ahead.head) {","if false && crate::chain::Link::decode(&plain).is_some_and(|l| l.prev != ahead.head) {"),
("25-second-box",St,"                    if !settled || self.told_elsewhere(b, number as u64)? {\n                        return Ok(());\n                    }\n","                    let _ = settled; return Ok(());\n"),
("35-told-elsewhere",St,"if !settled || self.told_elsewhere(b, number as u64)? {","if !settled {"),
("35-lacking",St,"                    if !self.chain.says(&change) {\n                        self.append(first, change)?;\n                    }","                    let _ = change;"),
("35-heal-others",St,"        if self.chain.length != told {","        if false && self.chain.length != told {"),
("38-journal-kept",J,"                if !over {","                if false && !over {"),
("38-switch-kept",J,"!self.chain.signers.contains_key(&old.log) && self.all_over(&old, from) && self.on_disk()","!self.chain.signers.contains_key(&old.log)"),
("38-go-over-takes",J,"            self.replica.receive(l, n, &sealed);\n        }\n        let over","            let _ = (l, n, &sealed);\n        }\n        let over"),
("38-listed-cut",J,".map_or(sent, |c| c.0).min(sent) } else { 0 };",".map_or(sent, |c| c.0).min(sent) } else { sent };"),
("25-lost-changes",St,"let Some(change) = lost.pop_front() else {","lost.clear(); let Some(change) = lost.pop_front() else {"),
("25-replace-access",C,"        self.access = access;\n        self.candidate = None;\n        self.ack = None;\n        self.refold();\n    }\n\n    pub fn cells","        self.set_access(access);\n    }\n\n    pub fn cells"),
("26-behind-itself",St,"if self.replica.behind_itself() {","if false && self.replica.behind_itself() {"),
("26-lost-answer",St,"                Some(_) => self.take_link(plain).map(|()| true),\n                None => Err(e.into()),","                _ => Err(e.into()),"),
("26-view-stays",St,"        let _ = std::fs::remove_file(self.dir.join(crate::app::VIEW));\n",""),
("27-signed",J,".map_or(0, |h| h.count).max(signed);",".map_or(0, |h| h.count).max(signed * 0);"),
("27-heard-kept",J,".max(before.get(log).map_or(0, |b| b.0));",";"),
("28-forked",St,"if !other || self.away(","if true || self.away("),
("28-close",J,".is_ok_and(|bytes| self.keys.signed(&log, n, &name, &bytes)) {",".is_ok() {"),
("28-pull",St,"                        if !self.keys.signed(&log, n, &name, &bytes) {\n                            continue;\n                        }\n",""),
("28-fetch",St,"?.filter(|bytes| self.keys.signed(&log, n, &name, bytes)) {","? {"),
("29-aside",J,"        whole_or_aside(dir, keys)?;\n","        let _ = whole_or_aside;\n"),
("29-state-only",J,"for file in [\"state\", \"access\"] {","for file in [\"state\"] {"),
("29-generation",K,"if let Some(plain) = self.ring.gens.values().find_map(|keys| crypto::open(&keys.index, LOCAL, body).ok()) {","if let Some(plain) = self.open_local(sealed) { let _ = body;"),
("30-damaged",A,"        if !self.view.damaged() {\n            return out;\n        }\n","        if true || !self.view.damaged() {\n            return out;\n        }\n"),
("31-switch-freely",R,"        if votes[i].other && !votes[i].held {","        if votes[i].other || !votes[i].held {"),
("31-agree-to-any",C,"held == id || rules::may_switch(id < held, &votes)","held == id || rules::may_switch(id < held, &votes) || true"),
("31-never-switch",C,"held == id || rules::may_switch(id < held, &votes)","held == id || rules::may_switch(id < held, &votes) && false"),
("31-stands-before",St,"if !agreed && self.replica.stands_before(&manifest) {","if false && !agreed && self.replica.stands_before(&manifest) {"),
("31-contested",St,"*at == u64::MAX && !self.replica.contested()","*at == u64::MAX"),
("31-offer-taken",St,"            if !self.put_once(*b, &name, &sealed)? {\n                return Ok(false);\n            }","            self.away(|| b.put(&name, &sealed))?;"),
("32-shut-out",St,"if listed && self.tried() > 0 && self.replica.shut_out(&self.replica.log) {","if false && listed && self.tried() > 0 && self.replica.shut_out(&self.replica.log) {"),
("32-close-shut",J," || self.replica.shut_out(&log);",";"),
("32-stuck-tried",St,"if self.replica.stuck() && self.tried() == 0 {","if self.replica.stuck() {"),
("33-named",C,".max(claimed).max(self.access.named(&self.log))",".max(claimed)"),
]
import subprocess,sys,os,threading,queue,json,time
S=os.environ["S"]
def edits(m):
    n,f,a,b=m
    return a if f is None else [(f,a,b)]
if sys.argv[1:]==["dry"]:
    for m in M:
        for f,a,b in edits(m):
            c=open(f"{S}/mut/w0/{f}").read().count(a)
            if c!=1: print(m[0],c)
    sys.exit()
q=queue.Queue(); [q.put(m) for m in M if not sys.argv[1:] or m[0] in sys.argv[1:]]
out={}; L=threading.Lock()
def work(k):
    wt=f"{S}/mut/w{k}"; env=dict(os.environ,CARGO_TARGET_DIR=f"{S}/mut/t{k}",TMPDIR="/dev/shm",RUST_TEST_THREADS="2")
    while True:
        try: m=q.get_nowait()
        except queue.Empty: return
        t=time.time(); src={}
        for f,a,b in edits(m):
            p=f"{wt}/{f}"; cur=open(p).read(); src.setdefault(p,cur); assert cur.count(a)==1,m[0]; open(p,"w").write(cur.replace(a,b))
        try:
            r=subprocess.run(["bash",os.environ.get("GATE",f"{S}/tools/mendgate.sh")],cwd=wt+"/core/records",env=env,capture_output=True,text=True,timeout=900)
            x=r.stdout+r.stderr
            fail=sorted({l.split()[1] for l in x.splitlines() if l.startswith("test ") and l.endswith("FAILED")} | {l.split()[1] for l in x.splitlines() if l.startswith("---- ")})
            v="BUILD "+x[-400:] if "could not compile" in x else ("caught "+",".join(fail) if r.returncode else "SURVIVED")
        except subprocess.TimeoutExpired: v="caught by timeout"
        finally:
            for p,c in src.items(): open(p,"w").write(c)
        with L: out[m[0]]=v; print(f"{m[0]}: {v[:260]} [{time.time()-t:.0f}s]",flush=True)
ts=[threading.Thread(target=work,args=(k,)) for k in range(int(os.environ.get("W","2")))]
[t.start() for t in ts]; [t.join() for t in ts]
print(sum(v=="SURVIVED" for v in out.values()),"survived of",len(out))
