//! Recognize a `pkg::partial` token at the cursor.

/// A `pkg::partial` completion request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrefixRequest {
    pub(crate) package: String,
    pub(crate) partial: String,
}

/// Parse `pkg::partial` ending at the cursor.
///
/// Only the plain form is recognized: `pkg:::partial`, backtick-quoted
/// names, text inside strings, and package names that R would not accept
/// return `None` so that R's completion handles them.
pub(crate) fn parse_prefix_request(line: &str, cursor_pos: usize) -> Option<PrefixRequest> {
    let before = line.get(..cursor_pos)?;
    if in_string_or_backticks(before) {
        return None;
    }

    let partial_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
        .last()
        .map_or(before.len(), |(i, _)| i);
    let partial = &before[partial_start..];
    if partial.starts_with(|c: char| c.is_ascii_digit() || c == '_') {
        return None;
    }

    let before_colons = before[..partial_start].strip_suffix("::")?;
    if before_colons.ends_with(':') {
        return None;
    }
    let package_start = before_colons
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '.')
        .last()
        .map_or(before_colons.len(), |(i, _)| i);
    let package = &before_colons[package_start..];
    if !is_package_name(package) {
        return None;
    }
    // `x$pkg::` or `x_pkg::` is not a namespace access.
    if before_colons[..package_start]
        .chars()
        .next_back()
        .is_some_and(|c| c == '_' || c == '$' || c == '@' || c == '`' || c.is_alphanumeric())
    {
        return None;
    }

    Some(PrefixRequest {
        package: package.to_owned(),
        partial: partial.to_owned(),
    })
}

/// R package names: ASCII letters, digits and dots, starting with a letter,
/// at least two characters, and not ending with a dot.
pub(crate) fn is_package_name(name: &str) -> bool {
    name.len() >= 2
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && !name.ends_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')
}

fn in_string_or_backticks(text: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(_), '\\') => {
                chars.next();
            }
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'' | '`') => quote = Some(c),
            _ => {}
        }
    }
    quote.is_some()
}
