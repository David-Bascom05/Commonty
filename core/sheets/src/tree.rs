//! A small file of the package as a tree, and written again with some of it
//! changed: what is not changed stays letter by letter
use crate::xml::{escaped, Tag, Tags};
use crate::{Refused, DAMAGED};

const DEEPEST: usize = 200;
const MOST: usize = 3_000_000;
/// lists that may not stand empty, or say how many they hold
const LISTS: [&str; 17] = ["mergeCells", "hyperlinks", "dataValidations", "conditionalFormattings", "sparklines", "sparklineGroup", "sparklineGroups", "protectedRanges", "ignoredErrors", "cellWatches", "rowBreaks", "colBreaks", "cols", "ext", "extLst", "sortState", "definedNames"];

pub(crate) struct Node<'a> {
    pub(crate) tag: Tag<'a>,
    pub(crate) kids: Vec<Node<'a>>,
    /// where its own end begins, and where it is past
    end: usize,
    to: usize,
}

/// What becomes of an element
#[derive(Default)]
pub(crate) struct Do {
    pub(crate) gone: bool,
    pub(crate) attrs: Vec<(&'static str, Option<String>)>,
    /// instead of all that is in it: words
    pub(crate) words: Option<String>,
    /// instead of it: XML
    pub(crate) xml: Option<String>,
}

impl<'a> Node<'a> {
    /// The elements of a file. One called `leaf` is not looked into
    pub(crate) fn read(xml: &'a str, leaf: &str) -> Result<Vec<Node<'a>>, Refused> {
        let (mut t, mut open, mut top, mut n) = (Tags::new(xml), Vec::<Node>::new(), Vec::new(), 0);
        while let Some(tag) = t.next()? {
            n += 1;
            if n > MOST || open.len() > DEEPEST {
                return Err(DAMAGED);
            }
            let done = if !tag.open {
                let mut x = open.pop().filter(|x| x.tag.name == tag.name).ok_or(DAMAGED)?;
                (x.end, x.to) = (tag.from, tag.to);
                x
            } else if tag.close {
                Node { end: tag.to, to: tag.to, tag, kids: Vec::new() }
            } else if tag.name == leaf {
                let to = t.past(&tag)?;
                Node { end: xml[..to].rfind("</").ok_or(DAMAGED)?, to, tag, kids: Vec::new() }
            } else {
                open.push(Node { end: tag.to, to: tag.to, tag, kids: Vec::new() });
                continue;
            };
            open.last_mut().map_or(&mut top, |x| &mut x.kids).push(done);
        }
        if open.is_empty() { Ok(top) } else { Err(DAMAGED) }
    }

    pub(crate) fn words(&self, xml: &str) -> Result<String, Refused> {
        let mut t = Tags::new(xml);
        t.at = self.tag.to;
        if self.tag.close { Ok(String::new()) } else { t.words() }
    }
    pub(crate) fn whole<'b>(&self, xml: &'b str) -> &'b str {
        &xml[self.tag.from..self.to]
    }
    pub(crate) fn kid(&self, name: &str) -> Option<&Node<'a>> {
        self.kids.iter().find(|k| k.tag.name == name)
    }
}

/// The file with each element as `rule` says, its outer one first. None where
/// nothing changes
pub(crate) fn changed(xml: &str, leaf: &str, rule: &mut dyn FnMut(&Node) -> Result<Do, Refused>) -> Result<Option<String>, Refused> {
    let nodes = Node::read(xml, leaf)?;
    let (mut out, mut done, mut any) = (String::with_capacity(xml.len() + 1024), 0, false);
    for n in &nodes {
        out.push_str(&xml[done..n.tag.from]);
        any = one(xml, n, rule, &mut out)?.is_none_or(|c| c) || any;
        done = n.to;
    }
    out.push_str(&xml[done..]);
    Ok(any.then_some(out))
}

// None where it is gone, else whether it changed
fn one(xml: &str, n: &Node, rule: &mut dyn FnMut(&Node) -> Result<Do, Refused>, out: &mut String) -> Result<Option<bool>, Refused> {
    let mut to = rule(n)?;
    if to.gone {
        return Ok(None);
    }
    if let Some(x) = to.xml {
        let other = x != n.whole(xml);
        out.push_str(&x);
        return Ok(Some(other));
    }
    let mut any = false;
    let inner = if let Some(w) = to.words {
        any = true;
        escaped(&w)
    } else {
        let (mut inner, mut done, mut left) = (String::new(), n.tag.to, 0);
        for k in &n.kids {
            inner.push_str(&xml[done..k.tag.from]);
            let had = one(xml, k, rule, &mut inner)?;
            left += usize::from(had.is_some());
            any = had.is_none_or(|c| c) || any;
            done = k.to;
        }
        if left < n.kids.len() && LISTS.contains(&n.tag.name) {
            if left == 0 {
                return Ok(None);
            }
            if n.tag.attr("count").is_some() {
                to.attrs.push(("count", Some(left.to_string())));
            }
        }
        if !n.tag.close {
            inner.push_str(&xml[done..n.end]);
        }
        inner
    };
    to.attrs.retain(|(k, v)| n.tag.attr(k).as_deref() != v.as_deref());
    if !any && to.attrs.is_empty() {
        out.push_str(n.whole(xml));
        return Ok(Some(false));
    }
    if to.attrs.is_empty() {
        out.push_str(&xml[n.tag.from..n.tag.to]);
    } else {
        out.push_str(&n.tag.with(&to.attrs, n.tag.close));
    }
    if !n.tag.close {
        out.push_str(&inner);
        out.push_str(&xml[n.end..n.to]);
    }
    Ok(Some(true))
}
