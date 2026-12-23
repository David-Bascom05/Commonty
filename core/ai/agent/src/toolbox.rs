//! Several tool sets as one (docs/design/ai.md, Agent): a session's Read and
//! Edit, Run and Net tools, each answering for the names it declares. A call
//! to a name no set declares is refused here, never passed to a set that
//! did not offer it.
use crate::Tools;
use commonty_ai::rules::Request;
use commonty_ai::runtime::backend::{Tool, ToolCall};

#[derive(Default)]
pub struct Toolbox {
    sets: Vec<Box<dyn Tools + Send>>,
}

impl Toolbox {
    pub fn with(mut self, set: Box<dyn Tools + Send>) -> Toolbox {
        self.sets.push(set);
        self
    }

    fn owner(&self, name: &str) -> Option<usize> {
        self.sets.iter().position(|s| s.specs().iter().any(|t| t.name == name))
    }
}

impl Tools for Toolbox {
    fn specs(&self) -> Vec<Tool> {
        let mut out: Vec<Tool> = Vec::new();
        for t in self.sets.iter().flat_map(|s| s.specs()) {
            // the first set to offer a name keeps it
            if !out.iter().any(|o| o.name == t.name) {
                out.push(t);
            }
        }
        out
    }

    fn request(&self, c: &ToolCall) -> Result<Request, String> {
        let i = self.owner(&c.name).ok_or("not a tool of this session")?;
        self.sets[i].request(c)
    }

    fn in_folder(&self, c: &ToolCall) -> bool {
        self.owner(&c.name).is_some_and(|i| self.sets[i].in_folder(c))
    }

    fn run(&mut self, c: &ToolCall) -> Result<String, String> {
        let i = self.owner(&c.name).ok_or("not a tool of this session")?;
        self.sets[i].run(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_ai::rules::Resource;
    use serde_json::json;

    struct One(&'static str, &'static str);
    impl Tools for One {
        fn specs(&self) -> Vec<Tool> {
            vec![Tool { name: self.0.into(), description: String::new(), parameters: json!({}) }]
        }
        fn request(&self, _: &ToolCall) -> Result<Request, String> {
            Ok(Request { name: self.0.into(), resources: vec![Resource::Domain("x.example".into())], change: false, risky: false })
        }
        fn in_folder(&self, _: &ToolCall) -> bool {
            self.0 == "Read"
        }
        fn run(&mut self, _: &ToolCall) -> Result<String, String> {
            Ok(self.1.into())
        }
    }
    fn call(name: &str) -> ToolCall {
        ToolCall { id: "1".into(), name: name.into(), arguments: "{}".into() }
    }

    #[test]
    fn each_call_goes_to_the_set_that_offered_its_name() {
        let mut b = Toolbox::default().with(Box::new(One("Read", "read ran"))).with(Box::new(One("Net", "net ran")));
        assert_eq!(b.specs().iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Read", "Net"]);
        assert_eq!(b.run(&call("Net")).unwrap(), "net ran");
        assert_eq!(b.run(&call("Read")).unwrap(), "read ran");
        assert!(b.in_folder(&call("Read")) && !b.in_folder(&call("Net")));
    }

    #[test]
    fn a_name_no_set_offered_is_refused_and_the_first_offer_of_a_name_wins() {
        let mut b = Toolbox::default().with(Box::new(One("Run", "first"))).with(Box::new(One("Run", "second")));
        assert_eq!(b.specs().len(), 1);
        assert_eq!(b.run(&call("Run")).unwrap(), "first");
        assert!(b.request(&call("Edit")).is_err());
        assert!(b.run(&call("Edit")).is_err());
        assert!(!b.in_folder(&call("Edit")));
    }
}
