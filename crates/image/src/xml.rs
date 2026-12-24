// SPDX-License-Identifier: MIT
//! Just enough XML to walk a drawing: elements and their attributes. Text, comments,
//! processing instructions and the document type are skipped, and only the five built-in
//! entities and character references are expanded, so nothing in a file can make it grow.

use crate::ImageError;

/// Most elements one document may hold.
const MAX_ELEMENTS: usize = 20_000;
/// Deepest nesting.
const MAX_DEPTH: usize = 32;

/// One element with its attributes and the elements inside it.
pub(crate) struct Element {
    pub name: String,
    pub attributes: Vec<(String, String)>,
    pub children: Vec<Element>,
}

impl Element {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

const BAD: ImageError = ImageError::Corrupt("the drawing is not well-formed XML");

/// The root element of `text`.
pub(crate) fn parse(text: &str) -> Result<Element, ImageError> {
    let mut open: Vec<Element> = Vec::new();
    let mut count = 0usize;
    let mut rest = text;
    loop {
        let start = rest.find('<').ok_or(ImageError::Truncated)?;
        rest = rest.get(start..).ok_or(BAD)?;
        if let Some(after) = skip(rest, "<!--", "-->")?
            .or(skip(rest, "<![CDATA[", "]]>")?)
            .or(skip(rest, "<?", "?>")?)
        {
            rest = after;
        } else if let Some(after) = rest.strip_prefix("<!") {
            // A document type, with its optional internal subset in brackets.
            let end = match (after.find('['), after.find('>')) {
                (Some(bracket), Some(close)) if bracket < close => after.find("]>").ok_or(BAD)? + 2,
                (_, Some(close)) => close + 1,
                _ => return Err(ImageError::Truncated),
            };
            rest = after.get(end..).ok_or(BAD)?;
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or(ImageError::Truncated)?;
            let name = after.get(..end).ok_or(BAD)?.trim();
            let done = open.pop().ok_or(BAD)?;
            if done.name != local(name) {
                return Err(BAD);
            }
            match open.last_mut() {
                Some(parent) => parent.children.push(done),
                None => return Ok(done),
            }
            rest = after.get(end + 1..).ok_or(BAD)?;
        } else {
            let (element, closed, after) = tag(rest.get(1..).ok_or(BAD)?)?;
            count += 1;
            if count > MAX_ELEMENTS || open.len() >= MAX_DEPTH {
                return Err(ImageError::TooLarge);
            }
            rest = after;
            if !closed {
                open.push(element);
            } else {
                match open.last_mut() {
                    Some(parent) => parent.children.push(element),
                    None => return Ok(element),
                }
            }
        }
    }
}

fn skip<'a>(rest: &'a str, from: &str, to: &str) -> Result<Option<&'a str>, ImageError> {
    let Some(after) = rest.strip_prefix(from) else {
        return Ok(None);
    };
    let end = after.find(to).ok_or(ImageError::Truncated)?;
    Ok(after.get(end + to.len()..))
}

/// The name without its namespace prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// Reads a start tag from just after its `<`: the element, whether it closes itself, and what
/// follows.
fn tag(text: &str) -> Result<(Element, bool, &str), ImageError> {
    let end = text
        .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
        .ok_or(ImageError::Truncated)?;
    let mut element = Element {
        name: local(text.get(..end).ok_or(BAD)?).to_string(),
        attributes: Vec::new(),
        children: Vec::new(),
    };
    let mut rest = text.get(end..).ok_or(BAD)?;
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix("/>") {
            return Ok((element, true, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Ok((element, false, after));
        }
        let equals = rest.find('=').ok_or(ImageError::Truncated)?;
        let key = rest.get(..equals).ok_or(BAD)?.trim();
        let value = rest.get(equals + 1..).ok_or(BAD)?.trim_start();
        let quote = value
            .chars()
            .next()
            .filter(|c| *c == '"' || *c == '\'')
            .ok_or(BAD)?;
        let value = value.get(1..).ok_or(BAD)?;
        let close = value.find(quote).ok_or(ImageError::Truncated)?;
        // `href` may carry a namespace; other attributes of foreign namespaces are kept whole so
        // that they cannot pass for the drawing's own.
        let key = if key == "xlink:href" { "href" } else { key };
        element
            .attributes
            .push((key.to_string(), unescape(value.get(..close).ok_or(BAD)?)));
        if element.attributes.len() > 256 {
            return Err(ImageError::TooLarge);
        }
        rest = value.get(close + 1..).ok_or(BAD)?;
    }
}

fn unescape(value: &str) -> String {
    if !value.contains('&') {
        return value.to_string();
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(rest.get(..at).unwrap_or_default());
        rest = rest.get(at..).unwrap_or_default();
        let known = rest
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| Some((end, rest.get(1..end)?)))
            .and_then(|(end, name)| {
                let c = match name {
                    "lt" => '<',
                    "gt" => '>',
                    "amp" => '&',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let code = name.strip_prefix('#')?;
                        let code = match code.strip_prefix('x') {
                            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                            None => code.parse().ok()?,
                        };
                        char::from_u32(code)?
                    }
                };
                Some((c, end))
            });
        match known {
            Some((c, end)) => {
                out.push(c);
                rest = rest.get(end + 1..).unwrap_or_default();
            }
            None => {
                out.push('&');
                rest = rest.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}
