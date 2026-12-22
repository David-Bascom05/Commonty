//! One shared namespace per maintenance turn, with durable fair continuation.
use std::collections::{BTreeMap,BTreeSet};
use serde::{Serialize,Deserialize};
#[derive(Default,Serialize,Deserialize)]
pub struct RecoveryCycle {
    after:String,
    next_at:u64,
    started:u64,
    results:BTreeMap<String,Result<bool,String>>,
}
impl RecoveryCycle {
    pub fn due(&self,now:u64)->bool{self.next_at<=now || self.next_at.saturating_sub(now)>60}
    pub fn select(&mut self,names:&BTreeSet<String>,now:u64)->Option<String>{
        if !self.due(now){return None;}
        self.results.retain(|name,_|names.contains(name));
        if let Some(name)=names.range((std::ops::Bound::Excluded(self.after.clone()),std::ops::Bound::Unbounded)).next(){
            if self.after.is_empty(){self.started=now;}return Some(name.clone());
        }
        self.after.clear();self.results.clear();self.started=now;names.first().cloned()
    }
    pub fn finish(&mut self,name:String,result:Result<bool,String>,now:u64){
        let result=result.map_err(|error|error.chars().take(1024).collect());
        self.after=name.clone();self.results.insert(name,result);self.next_at=now.saturating_add(60);
    }
    pub fn status(&self,names:&BTreeSet<String>)->crate::commands::SharedProtection {
        let mut status=crate::commands::SharedProtection{checked_at:self.started,..Default::default()};
        for name in names {match self.results.get(name){
            Some(Ok(true))=>status.protected+=1,
            Some(Ok(false))=>status.best_effort+=1,
            Some(Err(error))=>{status.pending+=1;if status.error.is_none(){status.error=Some(error.clone());}},
            None=>status.pending+=1,
        }}
        if status.pending>0 && status.error.is_none(){status.error=Some("shared namespaces await bounded maintenance".into());}status
    }
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn namespace_budget_is_fair_and_never_reports_unchecked_names_complete(){
        let names=BTreeSet::from(["a".into(),"b".into(),"c".into()]);let mut cycle=RecoveryCycle::default();
        for (i,name) in ["a","b","c"].iter().enumerate(){
            let now=i as u64*60;assert_eq!(cycle.select(&names,now).as_deref(),Some(*name));
            cycle.finish(name.to_string(),Ok(true),now);
            cycle=serde_json::from_slice(&serde_json::to_vec(&cycle).unwrap()).unwrap();
            assert_eq!(cycle.status(&names).pending,2-i);assert!(cycle.select(&names,now+1).is_none());
        }
        assert_eq!(cycle.status(&names).protected,3);
        assert_eq!(cycle.select(&names,180).as_deref(),Some("a"));assert_eq!(cycle.status(&names).pending,3);
        cycle.finish("a".into(),Err("failed".into()),180);
        assert_eq!(cycle.select(&names,240).as_deref(),Some("b"),"failure must not starve other namespaces");
        assert_eq!(cycle.status(&names).pending,3);
    }
}
