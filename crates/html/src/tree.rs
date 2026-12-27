//! The tree that the parser of foreign pages builds: elements and words, and nothing else.

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, ExpandedName, QualName, local_name, ns};

pub type Handle = Rc<Node>;

pub struct Node {
    /// Everything that is no element and no words has the empty name.
    name: QualName,
    is_element: bool,
    pub attributes: RefCell<Vec<Attribute>>,
    words: RefCell<Option<StrTendril>>,
    pub children: RefCell<Vec<Handle>>,
    parent: RefCell<Weak<Node>>,
}

impl Node {
    fn new(
        name: Option<QualName>,
        attributes: Vec<Attribute>,
        words: Option<StrTendril>,
    ) -> Handle {
        Rc::new(Node {
            is_element: name.is_some(),
            name: name.unwrap_or_else(|| QualName::new(None, ns!(), local_name!(""))),
            attributes: RefCell::new(attributes),
            words: RefCell::new(words),
            children: RefCell::default(),
            parent: RefCell::default(),
        })
    }

    /// The name of an element.
    pub fn element(&self) -> Option<&str> {
        self.is_element.then_some(&*self.name.local)
    }

    pub fn words(&self) -> Option<StrTendril> {
        self.words.borrow().clone()
    }

    pub fn attribute(&self, wanted: &str) -> Option<String> {
        let attributes = self.attributes.borrow();
        let found = attributes.iter().find(|one| &*one.name.local == wanted)?;
        Some(found.value.to_string())
    }

    /// Its parent and its place there.
    fn place(self: &Rc<Node>) -> Option<(Handle, usize)> {
        let parent = self.parent.borrow().upgrade()?;
        let is_self = |child: &Handle| Rc::ptr_eq(child, self);
        let at = parent.children.borrow().iter().position(is_self);
        Some((parent, at?))
    }

    fn leave(self: &Rc<Node>) {
        if let Some((parent, at)) = self.place() {
            parent.children.borrow_mut().remove(at);
        }
        *self.parent.borrow_mut() = Weak::new();
    }

    /// Puts something before the child at a place. Words go to the words before them.
    fn put(self: &Rc<Node>, at: usize, child: NodeOrText<Handle>) {
        let child = match child {
            NodeOrText::AppendNode(node) => node,
            NodeOrText::AppendText(text) => {
                let children = self.children.borrow();
                let before = at.checked_sub(1).and_then(|before| children.get(before));
                if let Some(before) = before
                    && let Some(words) = before.words.borrow_mut().as_mut()
                {
                    words.push_tendril(&text);
                    return;
                }
                Node::new(None, Vec::new(), Some(text))
            }
        };
        child.leave();
        *child.parent.borrow_mut() = Rc::downgrade(self);
        let mut children = self.children.borrow_mut();
        let at = at.min(children.len());
        children.insert(at, child);
    }
}

/// One after another: a page can have thousands of elements inside of each other.
impl Drop for Node {
    fn drop(&mut self) {
        let mut left = std::mem::take(self.children.get_mut());
        while let Some(node) = left.pop() {
            left.append(&mut node.children.borrow_mut());
        }
    }
}

pub struct Tree {
    document: Handle,
    /// What is in `<template>` is shown by scripts only. It goes here and is not read.
    aside: Handle,
}

impl Default for Tree {
    fn default() -> Tree {
        let nothing = || Node::new(None, Vec::new(), None);
        Tree {
            document: nothing(),
            aside: nothing(),
        }
    }
}

impl TreeSink for Tree {
    type Handle = Handle;
    type Output = Handle;
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) -> Handle {
        self.document
    }

    fn parse_error(&self, _message: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        target.name.expanded()
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        _: ElementFlags,
    ) -> Handle {
        Node::new(Some(name), attributes, None)
    }

    fn create_comment(&self, _text: StrTendril) -> Handle {
        Node::new(None, Vec::new(), None)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Handle {
        Node::new(None, Vec::new(), None)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        let end = parent.children.borrow().len();
        parent.put(end, child);
    }

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        if let Some((parent, at)) = sibling.place() {
            parent.put(at, child);
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        previous: &Handle,
        child: NodeOrText<Handle>,
    ) {
        match element.place() {
            Some((parent, at)) => parent.put(at, child),
            None => self.append(previous, child),
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, _target: &Handle) -> Handle {
        self.aside.clone()
    }

    fn same_node(&self, one: &Handle, other: &Handle) -> bool {
        Rc::ptr_eq(one, other)
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn add_attrs_if_missing(&self, target: &Handle, attributes: Vec<Attribute>) {
        let mut known = target.attributes.borrow_mut();
        for one in attributes {
            if known.iter().all(|other| other.name != one.name) {
                known.push(one);
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        target.leave();
    }

    fn reparent_children(&self, node: &Handle, parent: &Handle) {
        let children = std::mem::take(&mut *node.children.borrow_mut());
        for child in &children {
            *child.parent.borrow_mut() = Rc::downgrade(parent);
        }
        parent.children.borrow_mut().extend(children);
    }
}
