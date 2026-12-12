//! A small XML tree for Studio's instruction layouts (`model.ins`). Untouched elements are written
//! back exactly as they were read, so an edit changes only what it touches.

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    El(El),
    /// Text, comments and anything else between tags, kept exactly as read.
    Raw(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct El {
    pub tag: String,
    /// Attribute names and their decoded values, in file order.
    attrs: Vec<(String, String)>,
    pub kids: Vec<Node>,
    self_closing: bool,
    /// The start and end tag exactly as read; dropped when the element changes.
    raw_open: Option<String>,
    raw_close: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    prolog: String,
    pub root: El,
    epilog: String,
}

fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';') else { break };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn encode(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

impl El {
    pub fn new(tag: &str) -> El {
        El { tag: tag.to_string(), attrs: Vec::new(), kids: Vec::new(), self_closing: true, raw_open: None, raw_close: None }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.attrs.iter().any(|a| a.0 == name)
    }

    /// Sets an attribute (added at the end when new).
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if self.get(name) == Some(value.as_str()) {
            return;
        }
        match self.attrs.iter_mut().find(|a| a.0 == name) {
            Some(a) => a.1 = value,
            None => self.attrs.push((name.to_string(), value)),
        }
        self.raw_open = None;
    }

    pub fn unset(&mut self, name: &str) {
        if self.has(name) {
            self.attrs.retain(|a| a.0 != name);
            self.raw_open = None;
        }
    }

    /// Builder form of `set`.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> El {
        self.set(name, value);
        self
    }

    pub fn push(&mut self, kid: El) {
        self.kids.push(Node::El(kid));
        self.touch_kids();
    }

    pub fn insert(&mut self, at: usize, kid: El) {
        let pos = self.element_position(at);
        self.kids.insert(pos, Node::El(kid));
        self.touch_kids();
    }

    /// Removes the `at`-th child element.
    pub fn remove(&mut self, at: usize) -> Option<El> {
        let pos = self.element_position(at);
        if pos >= self.kids.len() {
            return None;
        }
        self.touch_kids();
        match self.kids.remove(pos) {
            Node::El(e) => Some(e),
            Node::Raw(_) => None,
        }
    }

    fn element_position(&self, at: usize) -> usize {
        self.kids.iter().enumerate().filter(|(_, k)| matches!(k, Node::El(_))).nth(at).map(|(i, _)| i).unwrap_or(self.kids.len())
    }

    fn touch_kids(&mut self) {
        if self.self_closing {
            self.self_closing = false;
            self.raw_open = None;
        }
    }

    pub fn elements(&self) -> impl Iterator<Item = &El> {
        self.kids.iter().filter_map(|k| if let Node::El(e) = k { Some(e) } else { None })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut El> {
        self.kids.iter_mut().filter_map(|k| if let Node::El(e) = k { Some(e) } else { None })
    }

    pub fn child(&self, tag: &str) -> Option<&El> {
        self.elements().find(|e| e.tag == tag)
    }

    pub fn child_mut(&mut self, tag: &str) -> Option<&mut El> {
        self.elements_mut().find(|e| e.tag == tag)
    }

    /// The element's text (for `<PaperType>A4</PaperType>`).
    pub fn text(&self) -> String {
        self.kids.iter().filter_map(|k| if let Node::Raw(r) = k { Some(decode(r)) } else { None }).collect()
    }

    pub fn set_text(&mut self, t: &str) {
        if self.text() == t {
            return;
        }
        self.kids.retain(|k| matches!(k, Node::El(_)));
        self.kids.insert(0, Node::Raw(encode(t)));
        self.touch_kids();
    }

    fn write(&self, out: &mut String) {
        match &self.raw_open {
            Some(r) => out.push_str(r),
            None => {
                out.push('<');
                out.push_str(&self.tag);
                for (k, v) in &self.attrs {
                    out.push_str(&format!(" {k}=\"{}\"", encode(v)));
                }
                out.push_str(if self.self_closing { " />" } else { ">" });
            }
        }
        if self.self_closing {
            return;
        }
        for k in &self.kids {
            match k {
                Node::El(e) => e.write(out),
                Node::Raw(r) => out.push_str(r),
            }
        }
        match &self.raw_close {
            Some(r) => out.push_str(r),
            None => out.push_str(&format!("</{}>", self.tag)),
        }
    }
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn err<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }

    /// Text up to the next tag that isn't a comment, declaration or processing instruction.
    fn raw_until_element(&mut self) -> String {
        let start = self.i;
        loop {
            match self.s[self.i..].find('<') {
                None => {
                    self.i = self.s.len();
                    break;
                }
                Some(k) => {
                    let at = self.i + k;
                    let rest = &self.s[at..];
                    let skip = if rest.starts_with("<!--") {
                        rest.find("-->").map(|e| e + 3)
                    } else if rest.starts_with("<![CDATA[") {
                        rest.find("]]>").map(|e| e + 3)
                    } else if rest.starts_with("<?") || rest.starts_with("<!") {
                        rest.find('>').map(|e| e + 1)
                    } else {
                        None
                    };
                    match skip {
                        Some(n) => self.i = at + n,
                        None => {
                            self.i = at;
                            break;
                        }
                    }
                }
            }
        }
        self.s[start..self.i].to_string()
    }

    fn element(&mut self) -> Result<El, String> {
        let open_start = self.i;
        let bytes = self.s.as_bytes();
        if bytes.get(self.i) != Some(&b'<') {
            return self.err("expected <");
        }
        // Find the end of the start tag, respecting quoted attribute values.
        let mut j = self.i + 1;
        let mut quote = 0u8;
        while j < bytes.len() {
            let c = bytes[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if j >= bytes.len() {
            return self.err("unclosed start tag");
        }
        let raw_open = &self.s[open_start..=j];
        let self_closing = raw_open.ends_with("/>");
        let inner = raw_open[1..raw_open.len() - if self_closing { 2 } else { 1 }].trim_end();
        let tag_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let tag = inner[..tag_end].to_string();
        let mut attrs = Vec::new();
        let mut rest = &inner[tag_end..];
        loop {
            rest = rest.trim_start();
            if rest.is_empty() {
                break;
            }
            let Some(eq) = rest.find('=') else { return self.err("attribute without a value") };
            let name = rest[..eq].trim().to_string();
            let after = rest[eq + 1..].trim_start();
            let q = after.chars().next().unwrap_or('"');
            let Some(close) = after[1..].find(q) else { return self.err("unclosed attribute value") };
            attrs.push((name, decode(&after[1..1 + close])));
            rest = &after[close + 2..];
        }
        self.i = j + 1;
        let mut el = El { tag, attrs, kids: Vec::new(), self_closing, raw_open: Some(raw_open.to_string()), raw_close: None };
        if self_closing {
            return Ok(el);
        }
        loop {
            let text = self.raw_until_element();
            if !text.is_empty() {
                el.kids.push(Node::Raw(text));
            }
            if self.i >= self.s.len() {
                return self.err(&format!("missing </{}>", el.tag));
            }
            if self.s[self.i..].starts_with("</") {
                let Some(e) = self.s[self.i..].find('>') else { return self.err("unclosed end tag") };
                let raw_close = &self.s[self.i..self.i + e + 1];
                if raw_close[2..raw_close.len() - 1].trim() != el.tag {
                    return self.err(&format!("</{}> expected", el.tag));
                }
                el.raw_close = Some(raw_close.to_string());
                self.i += e + 1;
                return Ok(el);
            }
            el.kids.push(Node::El(self.element()?));
        }
    }
}

impl Doc {
    pub fn parse(text: &str) -> Result<Doc, String> {
        let mut p = Parser { s: text, i: 0 };
        let prolog = p.raw_until_element();
        if p.i >= text.len() {
            return Err("no root element".into());
        }
        let root = p.element()?;
        let epilog = text[p.i..].to_string();
        Ok(Doc { prolog, root, epilog })
    }

    pub fn new(root: El) -> Doc {
        Doc { prolog: String::new(), root, epilog: String::new() }
    }

    pub fn write(&self) -> String {
        let mut out = self.prolog.clone();
        self.root.write(&mut out);
        out.push_str(&self.epilog);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_xml_writes_back_exactly_and_edits_stay_local() {
        let src = "\u{feff}<Instruction><GlobalSetting><PageSetup><PaperType>A4</PaperType><Margins>40 40 40 40</Margins></PageSetup></GlobalSetting><Pages><Page template=\"OneByTwo\"  IsLocked=\"False\"><Slot><Step SerializedIndex=\"0\" RectOffset=\"0 0 0 0\" /></Slot><Text TextValue=\"a &amp; b\" /></Page></Pages></Instruction>\r\n";
        let mut d = Doc::parse(src).unwrap();
        assert_eq!(d.write(), src);
        let pages = d.root.child_mut("Pages").unwrap();
        assert_eq!(pages.elements().next().unwrap().get("template"), Some("OneByTwo"));
        let t = pages.elements_mut().next().unwrap().child_mut("Text").unwrap();
        assert_eq!(t.get("TextValue"), Some("a & b"));
        t.set("TextValue", "x < y");
        let out = d.write();
        assert!(out.contains("<Text TextValue=\"x &lt; y\" />"));
        assert!(out.contains("<Page template=\"OneByTwo\"  IsLocked=\"False\">"), "the untouched parent keeps its spacing");
        assert_eq!(Doc::parse(&out).unwrap().write(), out);
        let ps = d.root.child("GlobalSetting").unwrap().child("PageSetup").unwrap();
        assert_eq!(ps.child("PaperType").unwrap().text(), "A4");
    }
}
