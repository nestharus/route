//! Python JSON strings retain isolated UTF-16 units locally, without changing the Codec.
use std::{
    fmt,
    ops::{Deref, Range},
};
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PyString {
    text: String,
    lone: Vec<(usize, u16)>,
}
impl From<&str> for PyString {
    fn from(s: &str) -> Self {
        Self {
            text: s.into(),
            lone: Vec::new(),
        }
    }
}
impl From<String> for PyString {
    fn from(text: String) -> Self {
        Self {
            text,
            lone: Vec::new(),
        }
    }
}
impl Deref for PyString {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}
impl PartialEq<str> for PyString {
    fn eq(&self, s: &str) -> bool {
        self.lone.is_empty() && self.text == s
    }
}
impl PartialEq<&str> for PyString {
    fn eq(&self, s: &&str) -> bool {
        self == *s
    }
}
impl fmt::Display for PyString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}
impl PyString {
    #[cfg(windows)]
    pub fn from_os(text: &std::ffi::OsStr) -> Self {
        use std::os::windows::ffi::OsStrExt;
        Self::from_units(text.encode_wide())
    }
    #[cfg(not(windows))]
    pub fn from_os(text: &std::ffi::OsStr) -> Self {
        text.to_string_lossy().into_owned().into()
    }
    #[cfg(windows)]
    pub fn to_os(&self) -> std::ffi::OsString {
        use std::os::windows::ffi::OsStringExt;
        let mut units = Vec::new();
        let mut lone = self.lone.iter().peekable();
        for (pos, c) in self.text.char_indices() {
            if lone.peek().is_some_and(|(p, _)| *p == pos) {
                units.push(lone.next().unwrap().1)
            } else {
                let mut buf = [0; 2];
                units.extend_from_slice(c.encode_utf16(&mut buf))
            }
        }
        std::ffi::OsString::from_wide(&units)
    }
    #[cfg(not(windows))]
    pub fn to_os(&self) -> std::ffi::OsString {
        self.text.clone().into()
    }
    pub fn slashes(mut self) -> Self {
        self.text = self.text.replace('\\', "/");
        self
    }
    pub fn starts_scalar(&self, prefix: &str) -> bool {
        self.text.starts_with(prefix) && self.lone.iter().all(|(p, _)| *p >= prefix.len())
    }
    pub fn as_str(&self) -> &str {
        &self.text
    }
    pub fn has_lone(&self) -> bool {
        !self.lone.is_empty()
    }
    pub fn append(&mut self, other: &Self) {
        let offset = self.text.len();
        self.text.push_str(&other.text);
        self.lone
            .extend(other.lone.iter().map(|(p, u)| (p + offset, *u)));
    }
    pub fn join(parts: &[Self], sep: &str) -> Self {
        let mut out = Self::default();
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                out.text.push_str(sep)
            }
            out.append(p)
        }
        out
    }
    pub fn format(template: &str, args: &[Self]) -> Self {
        let mut out = Self::default();
        let mut parts = template.split("{}");
        out.text.push_str(parts.next().unwrap());
        for (p, arg) in parts.zip(args) {
            out.append(arg);
            out.text.push_str(p)
        }
        out
    }
    /// Byte ranges come from regex matches over the analysis view. Isolated units
    /// occupy a replacement scalar there, with their identity retained separately.
    pub fn slice(&self, range: Range<usize>) -> Self {
        Self {
            text: self.text[range.clone()].into(),
            lone: self
                .lone
                .iter()
                .filter(|(p, _)| range.contains(p))
                .map(|(p, u)| (p - range.start, *u))
                .collect(),
        }
    }
    pub fn decode(token: &str) -> Result<Self, String> {
        if !token.starts_with('"') || !token.ends_with('"') || token.len() < 2 {
            return Err("string delimiter".into());
        }
        let mut units = Vec::<u16>::new();
        let mut chars = token[1..token.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                let c = chars.next().ok_or("string escape")?;
                let unit = match c {
                    '"' => 34,
                    '\\' => 92,
                    '/' => 47,
                    'b' => 8,
                    'f' => 12,
                    'n' => 10,
                    'r' => 13,
                    't' => 9,
                    'u' => {
                        let mut u = 0;
                        for _ in 0..4 {
                            u = (u << 4)
                                | chars
                                    .next()
                                    .and_then(|x| x.to_digit(16))
                                    .ok_or("unicode escape")?
                                    as u16;
                        }
                        u
                    }
                    _ => return Err("string escape".into()),
                };
                units.push(unit);
            } else {
                if c < ' ' || c == '"' {
                    return Err("string control or quote".into());
                }
                let mut buf = [0; 2];
                units.extend_from_slice(c.encode_utf16(&mut buf));
            }
        }
        Ok(Self::from_units(units))
    }
    fn from_units(units: impl IntoIterator<Item = u16>) -> Self {
        let mut out = Self::default();
        for c in char::decode_utf16(units) {
            match c {
                Ok(c) => out.text.push(c),
                Err(e) => {
                    out.lone.push((out.text.len(), e.unpaired_surrogate()));
                    out.text.push('\u{fffd}')
                }
            }
        }
        out
    }
    pub fn quote(&self, ascii: bool) -> String {
        let mut out = String::from("\"");
        let mut lone = self.lone.iter().peekable();
        for (i, c) in self.text.char_indices() {
            if lone.peek().is_some_and(|(p, _)| *p == i) {
                let (_, u) = lone.next().unwrap();
                out.push_str(&format!("\\u{u:04x}"));
                continue;
            }
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if c < ' ' || (ascii && c > '~') => {
                    let mut buf = [0; 2];
                    for u in c.encode_utf16(&mut buf) {
                        out.push_str(&format!("\\u{u:04x}"))
                    }
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
}
