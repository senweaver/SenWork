// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IndentTransform {
    Identity,
    Shift { remove: String, add: String },
    Columns { delta: isize, tab_width: usize, tabs: bool },
}

pub fn leading_whitespace(line: &str) -> &str {
    let end = line
        .find(|c: char| c != ' ' && c != '\t')
        .unwrap_or(line.len());
    &line[..end]
}

fn trim_eol(line: &str) -> &str {
    line.trim_end_matches(['\n', '\r'])
}

fn common_suffix_len(a: &str, b: &str) -> usize {
    a.bytes()
        .rev()
        .zip(b.bytes().rev())
        .take_while(|(x, y)| x == y)
        .count()
}

fn indent_width(indent: &str, tab_width: usize) -> usize {
    let mut width = 0usize;
    for c in indent.chars() {
        if c == '\t' {
            width = (width / tab_width + 1) * tab_width;
        } else {
            width += 1;
        }
    }
    width
}

fn render_indent(width: usize, tab_width: usize, tabs: bool) -> String {
    if tabs {
        let mut out = "\t".repeat(width / tab_width);
        out.push_str(&" ".repeat(width % tab_width));
        out
    } else {
        " ".repeat(width)
    }
}

pub fn describe_indent(indent: &str) -> String {
    if indent.is_empty() {
        return "no indentation".to_string();
    }
    let tabs = indent.chars().filter(|c| *c == '\t').count();
    let spaces = indent.len() - tabs;
    match (tabs, spaces) {
        (0, s) => format!("{s} space{}", if s == 1 { "" } else { "s" }),
        (t, 0) => format!("{t} tab{}", if t == 1 { "" } else { "s" }),
        (t, s) => format!(
            "{t} tab{} + {s} space{}",
            if t == 1 { "" } else { "s" },
            if s == 1 { "" } else { "s" }
        ),
    }
}

impl IndentTransform {
    pub fn infer<'a, I>(pairs: I) -> Option<Self>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        let indents: Vec<(&str, &str)> = pairs
            .into_iter()
            .map(|(old, file)| (trim_eol(old), trim_eol(file)))
            .filter(|(old, file)| !old.trim().is_empty() || !file.trim().is_empty())
            .map(|(old, file)| (leading_whitespace(old), leading_whitespace(file)))
            .collect();
        if indents.is_empty() {
            return Some(Self::Identity);
        }
        Self::infer_shift(&indents).or_else(|| Self::infer_columns(&indents))
    }

    fn infer_shift(indents: &[(&str, &str)]) -> Option<Self> {
        let mut found: Option<(&str, &str)> = None;
        for (old, file) in indents {
            let common = common_suffix_len(old, file);
            let remove = &old[..old.len() - common];
            let add = &file[..file.len() - common];
            match found {
                None => found = Some((remove, add)),
                Some((r, a)) if r == remove && a == add => {}
                Some(_) => return None,
            }
        }
        let (remove, add) = found?;
        if remove.is_empty() && add.is_empty() {
            Some(Self::Identity)
        } else {
            Some(Self::Shift {
                remove: remove.to_string(),
                add: add.to_string(),
            })
        }
    }

    fn infer_columns(indents: &[(&str, &str)]) -> Option<Self> {
        let file_tabs = indents.iter().any(|(_, file)| file.contains('\t'));
        let file_spaces = indents.iter().any(|(_, file)| file.contains(' '));
        if file_tabs && file_spaces {
            return None;
        }
        for tab_width in [4usize, 8, 2] {
            let mut delta: Option<isize> = None;
            let consistent = indents.iter().all(|(old, file)| {
                let d = indent_width(file, tab_width) as isize - indent_width(old, tab_width) as isize;
                match delta {
                    None => {
                        delta = Some(d);
                        true
                    }
                    Some(prev) => prev == d,
                }
            });
            if consistent {
                return Some(Self::Columns {
                    delta: delta.unwrap_or(0),
                    tab_width,
                    tabs: file_tabs,
                });
            }
        }
        None
    }

    pub fn is_identity(&self) -> bool {
        matches!(self, Self::Identity)
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Identity => "trailing whitespace only".to_string(),
            Self::Shift { remove, add } if remove.is_empty() => {
                format!("indentation +{}", describe_indent(add))
            }
            Self::Shift { remove, add } if add.is_empty() => {
                format!("indentation -{}", describe_indent(remove))
            }
            Self::Shift { remove, add } => format!(
                "indentation {} -> {}",
                describe_indent(remove),
                describe_indent(add)
            ),
            Self::Columns {
                delta,
                tab_width,
                tabs,
            } => {
                let style = if *tabs { "tabs" } else { "spaces" };
                if *delta == 0 {
                    format!("indentation converted to {style} (tab width {tab_width})")
                } else {
                    format!(
                        "indentation converted to {style} and shifted by {delta:+} columns (tab width {tab_width})"
                    )
                }
            }
        }
    }

    pub fn apply_line(&self, line: &str) -> Option<String> {
        let content = trim_eol(line);
        let eol = &line[content.len()..];
        if content.trim().is_empty() {
            return Some(line.to_string());
        }
        let indent = leading_whitespace(content);
        let body = &content[indent.len()..];
        let new_indent = match self {
            Self::Identity => return Some(line.to_string()),
            Self::Shift { remove, add } => {
                let rest = indent.strip_prefix(remove.as_str())?;
                format!("{add}{rest}")
            }
            Self::Columns {
                delta,
                tab_width,
                tabs,
            } => {
                let width = indent_width(indent, *tab_width) as isize + delta;
                if width < 0 {
                    return None;
                }
                render_indent(width as usize, *tab_width, *tabs)
            }
        };
        Some(format!("{new_indent}{body}{eol}"))
    }

    pub fn apply_text(&self, text: &str) -> Result<String, usize> {
        if self.is_identity() {
            return Ok(text.to_string());
        }
        let mut out = String::with_capacity(text.len() + 64);
        for (idx, line) in text.split_inclusive('\n').enumerate() {
            match self.apply_line(line) {
                Some(rewritten) => out.push_str(&rewritten),
                None => return Err(idx + 1),
            }
        }
        Ok(out)
    }
}
