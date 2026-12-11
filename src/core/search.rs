//! Text search in one string or over a whole document.

use super::doc::{Doc, Result};
use regex::{Regex, RegexBuilder};

#[derive(Clone, Copy, Default)]
pub struct Options {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
}

pub fn build(query: &str, o: Options) -> std::result::Result<Regex, regex::Error> {
    let mut pattern = if o.regex {
        query.to_string()
    } else {
        regex::escape(query)
    };
    if o.whole_word {
        pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}");
    }
    RegexBuilder::new(&pattern)
        .case_insensitive(!o.case_sensitive)
        .multi_line(true)
        .build()
}

pub struct Hit {
    pub node: i64,
    /// Line number from 1, or 0 for a match in the name or tags.
    pub line: usize,
    /// Character offsets of the match in the body.
    pub start: usize,
    pub end: usize,
    pub snippet: String,
}

/// Matches in all nodes, stopping at `limit`: first nodes whose name or tags
/// match, then matches in the texts.
pub fn all_nodes(doc: &Doc, re: &Regex, limit: usize) -> Result<Vec<Hit>> {
    let mut hits = Vec::new();
    let found = |text: &str| re.find_iter(text).any(|m| !m.is_empty());
    for node in doc.walk() {
        let Some(p) = doc.get(node) else { continue };
        let snippet = if found(&p.name) {
            "(name)".to_string()
        } else if found(&p.tags) {
            format!("(tags: {})", p.tags)
        } else {
            continue;
        };
        hits.push(Hit {
            node,
            line: 0,
            start: 0,
            end: 0,
            snippet,
        });
        if hits.len() >= limit {
            return Ok(hits);
        }
    }
    doc.for_each_body(|node, body| {
        // Count lines and characters incrementally, from the previous match.
        let (mut byte, mut chars, mut line) = (0, 0, 1);
        for m in re.find_iter(body).filter(|m| !m.is_empty()) {
            let skipped = &body[byte..m.start()];
            chars += skipped.chars().count();
            line += skipped.bytes().filter(|&b| b == b'\n').count();
            byte = m.start();
            let from = body[..m.start()].rfind('\n').map_or(0, |i| i + 1);
            let to = body[m.start()..]
                .find('\n')
                .map_or(body.len(), |i| m.start() + i);
            let lead: Vec<char> = body[from..m.start()].chars().rev().take(40).collect();
            let mut snippet: String = lead.into_iter().rev().collect();
            snippet.extend(body[m.start()..to].chars().take(80));
            hits.push(Hit {
                node,
                line,
                start: chars,
                end: chars + m.as_str().chars().count(),
                snippet,
            });
            if hits.len() >= limit {
                return false;
            }
        }
        true
    })?;
    Ok(hits)
}

/// Score of `query` as a subsequence of `text`, higher is better.
fn fuzzy(query: &str, text: &str) -> Option<i64> {
    let text = text.to_lowercase();
    if let Some(i) = text.find(query) {
        return Some(10_000 - i as i64 - text.len() as i64);
    }
    let mut rest = text.chars().enumerate();
    let mut score = 0;
    let mut last = 0;
    for q in query.chars() {
        let (i, _) = rest.find(|&(_, c)| c == q)?;
        score -= (i - last) as i64;
        last = i;
    }
    Some(score)
}

/// Nodes whose name or tags match, best first. An empty query lists all.
pub fn names(doc: &Doc, query: &str, limit: usize) -> Vec<i64> {
    let query = query.to_lowercase();
    let mut found: Vec<(i64, i64)> = doc
        .walk()
        .into_iter()
        .filter_map(|id| {
            let c = doc.get(id)?;
            let score =
                fuzzy(&query, &c.name).or_else(|| fuzzy(&query, &c.tags).map(|s| s - 20_000))?;
            Some((score, id))
        })
        .collect();
    if !query.is_empty() {
        found.sort_by_key(|&(score, _)| -score);
    }
    found.into_iter().take(limit).map(|(_, id)| id).collect()
}
