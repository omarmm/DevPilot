//! Pure helpers for comparing and merging Git and SSH configuration text.

use std::ops::Range;

use crate::paths::{GIT_BEGIN, GIT_END, SSH_BEGIN, SSH_END};

/// Lower-case letters and digits only, so `tech-wealth` and `techwealth` compare equal.
pub fn norm(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The text with the DevPilot managed block between the markers removed.
pub fn without_block(text: &str, begin: &str, end: &str) -> String {
    match (text.find(begin), text.find(end)) {
        (Some(start), Some(finish)) if start < finish => {
            format!("{}{}", &text[..start], &text[finish + end.len()..])
        }
        _ => text.to_string(),
    }
}

pub fn without_git_block(text: &str) -> String {
    without_block(text, GIT_BEGIN, GIT_END)
}

pub fn without_ssh_block(text: &str) -> String {
    without_block(text, SSH_BEGIN, SSH_END)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshBlock {
    pub names: Vec<String>,
    pub text: String,
}

/// `Host` blocks of an SSH config. Lines before the first `Host` are ignored.
pub fn ssh_blocks(text: &str) -> Vec<SshBlock> {
    let mut blocks: Vec<SshBlock> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("host ") || lower.starts_with("host\t") {
            blocks.push(SshBlock {
                names: trimmed[4..]
                    .split_whitespace()
                    .map(str::to_string)
                    .collect(),
                text: String::new(),
            });
        } else if lower.starts_with("match ") {
            blocks.push(SshBlock {
                names: Vec::new(),
                text: String::new(),
            });
        }
        if let Some(block) = blocks.last_mut() {
            block.text.push_str(line);
            block.text.push('\n');
        }
    }
    for block in &mut blocks {
        block.text = block.text.trim_end().to_string();
    }
    blocks.retain(|b| !b.names.is_empty());
    blocks
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSection {
    /// Lower-case header with collapsed whitespace, used for comparison.
    pub key: String,
    pub header: String,
    pub text: String,
    pub lines: Range<usize>,
}

/// Sections (`[name]` / `[name "sub"]`) with their line ranges.
pub fn git_sections(text: &str) -> Vec<GitSection> {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim_start().starts_with('['))
        .map(|(i, _)| i)
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            let header = lines[start].trim().to_string();
            let key = header
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            GitSection {
                key,
                header,
                text: lines[start..end].join("\n").trim_end().to_string(),
                lines: start..end,
            }
        })
        .collect()
}

/// The directory a `[includeIf "gitdir:…"]` section applies to, with `~`
/// expanded and a trailing `/` or `/**` removed.
pub fn includeif_dir(section: &GitSection, home: &str) -> Option<String> {
    let rest = section.key.strip_prefix("[includeif \"")?;
    let rest = rest
        .strip_prefix("gitdir:")
        .or_else(|| rest.strip_prefix("gitdir/i:"))?;
    let rest = rest.strip_suffix("\"]")?;
    // The key is lower-cased; read the real casing from the header.
    let at = section.header.to_lowercase().find(rest)?;
    let original = &section.header[at..at + rest.len()];
    let expanded = match original.strip_prefix("~/") {
        Some(tail) => format!("{}/{tail}", home.trim_end_matches('/')),
        None => original.to_string(),
    };
    Some(
        expanded
            .trim_end_matches('*')
            .trim_end_matches('/')
            .to_string(),
    )
}

/// Remove whole line ranges, keeping everything else byte for byte.
pub fn remove_lines(text: &str, ranges: &[Range<usize>]) -> String {
    let mut out = String::new();
    for (index, line) in text.split_inclusive('\n').enumerate() {
        if !ranges.iter().any(|r| r.contains(&index)) {
            out.push_str(line);
        }
    }
    out
}

/// The value of the first `key = value` line, if any.
pub fn value_of(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (k, v) = line.split_once('=')?;
        k.trim()
            .eq_ignore_ascii_case(key)
            .then(|| v.trim().to_string())
    })
}

/// Number of lines present in one text but not the other.
pub fn changed_lines(a: &str, b: &str) -> usize {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    a.iter().filter(|l| !b.contains(l)).count() + b.iter().filter(|l| !a.contains(l)).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_without_punctuation() {
        assert_eq!(norm("tech-wealth"), norm("TechWealth"));
    }

    #[test]
    fn ssh_blocks_skip_managed_text_and_globals() {
        let text = "# >>> Linux Work Setup managed SSH aliases >>>\nHost a\n  HostName x\n# <<< Linux Work Setup managed SSH aliases <<<\n\nHost prod\n    HostName 1.2.3.4\n    Port 22\n";
        let blocks = ssh_blocks(&without_ssh_block(text));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].names, ["prod"]);
        assert!(blocks[0].text.contains("Port 22"));
    }

    #[test]
    fn includeif_dirs_are_normalised_and_removable() {
        let text = "[user]\n\tname = a\n[includeIf \"gitdir:~/Projects/Psu/\"]\n\tpath = ~/.gitconfig-psu\n[core]\n\tx = 1\n";
        let sections = git_sections(text);
        assert_eq!(sections.len(), 3);
        assert_eq!(
            includeif_dir(&sections[1], "/home/u").unwrap(),
            "/home/u/Projects/Psu"
        );
        let rest = remove_lines(text, &[sections[1].lines.clone()]);
        assert_eq!(rest, "[user]\n\tname = a\n[core]\n\tx = 1\n");
        assert_eq!(value_of("\tname = Omar\n", "name").unwrap(), "Omar");
    }
}
