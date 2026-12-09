use crate::error::Error;
use quick_xml::escape::unescape;
use quick_xml::events::Event;
use quick_xml::Reader;

#[derive(Debug, Clone, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Node {
    Element(Element),
    Text(String),
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        let local = !name.contains(':');
        self.attrs
            .iter()
            .find(|(key, _)| key == name || (local && has_local_name(key, name)))
            .map(|(_, v)| v.as_str())
    }

    pub fn attributes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.attrs.iter().enumerate().flat_map(|(index, (key, value))| {
            let name = local_name(key);
            let qualified = (name.len() != key.len()).then_some((key.as_str(), value.as_str()));
            let first = !self.attrs[..index].iter().any(|(earlier, _)| local_name(earlier) == name);
            qualified.into_iter().chain(first.then_some((name, value.as_str())))
        })
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name == name)
    }

    pub fn children<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Element> + 'a {
        self.elements().filter(move |e| e.name == name)
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        for node in &self.children {
            match node {
                Node::Text(t) => out.push_str(t),
                Node::Element(e) => out.push_str(&e.text()),
            }
        }
        out
    }
}

pub fn parse(bytes: &[u8]) -> Result<Element, Error> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::new("xml is not valid UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    let mut reader = Reader::from_str(text);
    let config = reader.config_mut();
    config.trim_text_start = false;
    config.trim_text_end = false;

    let mut stack: Vec<Element> = vec![Element {
        name: String::from("#document"),
        ..Element::default()
    }];
    let mut elements: usize = 0;

    loop {
        let event = reader.read_event()?;
        if matches!(event, Event::Start(_) | Event::Empty(_)) {
            elements += 1;
            if elements > crate::limits::MAX_XML_ELEMENTS {
                return Err(Error::limit(format!(
                    "document is too large to convert: a part has more than {} XML elements",
                    crate::limits::MAX_XML_ELEMENTS
                )));
            }
        }
        match event {
            Event::Start(start) => {
                if stack.len() > crate::limits::MAX_XML_DEPTH {
                    return Err(Error::limit(format!("xml: elements are nested more than {} levels deep", crate::limits::MAX_XML_DEPTH)));
                }
                stack.push(element(&start)?)
            }
            Event::Empty(start) => {
                let el = element(&start)?;
                push_child(&mut stack, Node::Element(el));
            }
            Event::End(_) => {
                let el = stack.pop().ok_or_else(|| Error::new("xml: unbalanced end tag"))?;
                if stack.is_empty() {
                    return Err(Error::new("xml: unbalanced end tag"));
                }
                push_child(&mut stack, Node::Element(el));
            }
            Event::Text(t) => {
                let raw = t.into_inner();
                let value = unescape(&raw).map_err(|e| Error::new(format!("xml: {e}")))?;
                push_text(&mut stack, &value);
            }
            Event::CData(c) => {
                let value = c.into_inner();
                push_text(&mut stack, &value);
            }
            Event::GeneralRef(r) => {
                let name = r.into_inner();
                let resolved: String = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
                } else if let Some(dec) = name.strip_prefix('#') {
                    dec.parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
                } else {
                    quick_xml::escape::resolve_predefined_entity(&name).map(str::to_string).unwrap_or_default()
                };
                push_text(&mut stack, &resolved);
            }
            Event::Eof => break,
            _ => {}
        }
    }

    let mut root = stack.pop().ok_or_else(|| Error::new("xml: empty document"))?;
    if !stack.is_empty() {
        return Err(Error::new("xml: unclosed element"));
    }
    std::mem::take(&mut root.children)
        .into_iter()
        .find_map(|node| match node {
            Node::Element(el) => Some(el),
            Node::Text(_) => None,
        })
        .ok_or_else(|| Error::new("xml: no root element"))
}

fn element(start: &quick_xml::events::BytesStart<'_>) -> Result<Element, Error> {
    let name = local(start.name().as_ref());
    let mut attrs: Vec<(String, String)> = Vec::new();
    for attr in start.attributes() {
        let attr = attr.map_err(|e| Error::new(format!("xml attribute: {e}")))?;
        let qualified: &str = attr.key.as_ref();
        let normalized = attr
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|e| Error::new(format!("xml attribute: {e}")))?;
        let value = match unescape(&normalized) {
            Ok(v) => v.into_owned(),
            Err(_) => normalized.into_owned(),
        };
        attrs.push((qualified.to_string(), value));
    }
    Ok(Element {
        name,
        attrs,
        children: Vec::new(),
    })
}

fn local(qualified: &str) -> String {
    local_name(qualified).to_owned()
}

fn local_name(qualified: &str) -> &str {
    qualified.rsplit(':').next().unwrap_or(qualified)
}

fn has_local_name(key: &str, name: &str) -> bool {
    key.len() > name.len() && key.as_bytes()[key.len() - name.len() - 1] == b':' && key.ends_with(name)
}

fn push_child(stack: &mut [Element], node: Node) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    }
}

fn push_text(stack: &mut [Element], value: &str) {
    if value.is_empty() {
        return;
    }
    if let Some(parent) = stack.last_mut() {
        if let Some(Node::Text(existing)) = parent.children.last_mut() {
            existing.push_str(value);
        } else {
            parent.children.push(Node::Text(value.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_are_found_by_qualified_and_local_name() {
        let root = parse(br#"<r xmlns:a="A" xmlns:b="B"><e a:x="1" b:x="2" x="3" y="4" a:b:z="5"/></r>"#).unwrap();
        let e = root.child("e").unwrap();
        assert_eq!(e.attr("a:x"), Some("1"));
        assert_eq!(e.attr("b:x"), Some("2"));
        assert_eq!(e.attr("x"), Some("1"));
        assert_eq!(e.attr("y"), Some("4"));
        assert_eq!(e.attr("z"), Some("5"));
        assert_eq!(e.attr("b:z"), None);
        assert_eq!(e.attr("a:b:z"), Some("5"));
        assert_eq!(e.attr("missing"), None);
    }

    #[test]
    fn attributes_lists_each_qualified_name_and_the_first_of_each_local_name() {
        let root = parse(br#"<e a:x="1" b:x="2" y="4" c:y="5"/>"#).unwrap();
        let listed: Vec<(&str, &str)> = root.attributes().collect();
        assert_eq!(listed, [("a:x", "1"), ("x", "1"), ("b:x", "2"), ("y", "4"), ("c:y", "5")]);
    }
}
