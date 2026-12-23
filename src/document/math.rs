//! Linear text for a conservative subset of Word's Office Math (OMML).
//! Never join a numerator to its denominator, or silently drop a structure
//! whose visual meaning we cannot preserve.
use quick_xml::{events::BytesStart, name::ResolveResult};

pub(super) fn is_math(ns: &ResolveResult<'_>) -> bool {
    matches!(ns, ResolveResult::Bound(name) if matches!(name.0,
        b"http://schemas.openxmlformats.org/officeDocument/2006/math" |
        b"http://purl.oclc.org/ooxml/officeDocument/math"))
}

pub(super) enum Action {
    Continue,
    Text,
    Skip,
}

enum Part {
    Equation,
    Run,
    Group,
    Arguments(&'static [&'static [u8]]),
}

#[derive(Default)]
pub(super) struct Math {
    stack: Vec<(usize, Part)>,
    start: usize,
    unsupported: bool,
}

impl Math {
    pub(super) fn active(&self) -> bool {
        !self.stack.is_empty()
    }

    pub(super) fn open(&mut self, e: &BytesStart, depth: usize, text: &mut String) -> Action {
        let name = e.local_name();
        let key = name.as_ref();
        let Some((_, parent)) = self.stack.last_mut() else {
            debug_assert_eq!(key, b"oMath");
            self.stack.push((depth, Part::Equation));
            self.start = text.len();
            self.unsupported = false;
            return Action::Continue;
        };
        if self.unsupported {
            return Action::Skip;
        }
        let part = match (parent, key) {
            (_, b"ctrlPr" | b"rPr" | b"argPr" | b"sSubPr" | b"sSupPr" | b"sSubSupPr") => {
                return Action::Skip;
            }
            (Part::Run, b"t") => return Action::Text,
            (Part::Equation | Part::Group, b"r") => Part::Run,
            (Part::Equation | Part::Group, b"f") => Part::Arguments(&[b"num", b"den"]),
            (Part::Equation | Part::Group, b"sSup") => Part::Arguments(&[b"e", b"sup"]),
            (Part::Equation | Part::Group, b"sSub") => Part::Arguments(&[b"e", b"sub"]),
            (Part::Equation | Part::Group, b"sSubSup") => Part::Arguments(&[b"e", b"sub", b"sup"]),
            (Part::Arguments(_), b"fPr") => return Action::Continue,
            (Part::Arguments(_), b"type") => {
                // A noBar stack can be a binomial coefficient, not a quotient.
                self.unsupported = !e.attributes().any(|a| {
                    a.is_ok_and(|a| {
                        a.key.local_name().as_ref() == b"val"
                            && matches!(a.value.as_ref(), b"bar" | b"skw" | b"lin")
                    })
                });
                return Action::Skip;
            }
            (Part::Arguments(rest), _) if rest.first().copied() == Some(key) => {
                *rest = &rest[1..];
                text.push_str(match key {
                    b"den" => "/(",
                    b"sup" => "^(",
                    b"sub" => "_(",
                    _ => "(",
                });
                Part::Group
            }
            _ => {
                self.unsupported = true;
                return Action::Skip;
            }
        };
        self.stack.push((depth, part));
        Action::Continue
    }

    /// Return true only when this closing tag finishes an omitted equation.
    pub(super) fn close(&mut self, depth: usize, text: &mut String) -> bool {
        if !matches!(self.stack.last(), Some((d, _)) if *d == depth) {
            return false;
        }
        match self.stack.pop().unwrap().1 {
            Part::Group => text.push(')'),
            Part::Arguments(rest) if !rest.is_empty() => self.unsupported = true,
            Part::Equation if self.unsupported => {
                text.truncate(self.start);
                // Keep surrounding digits apart with the Unicode object placeholder.
                text.push('\u{fffc}');
                return true;
            }
            _ => {}
        }
        false
    }
}
