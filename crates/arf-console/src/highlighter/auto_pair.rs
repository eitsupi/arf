//! Auto-pair policy for the editor.
//!
//! Decides whether typing an opening delimiter should insert its closing
//! counterpart, using a lexical approximation of the text before the cursor.

use std::ops::Range;

const AUTO_PAIR_FOLLOWING_CLOSERS: [char; 6] = [')', ']', '}', '\'', '"', '`'];

pub(super) fn should_open_auto_pair(
    buffer: &str,
    insertion_point: usize,
    pair: (char, char),
    selection: Option<Range<usize>>,
) -> bool {
    if selection.is_some() {
        return true;
    }

    let positionally_allowed = insertion_point == buffer.len()
        || buffer[insertion_point..]
            .chars()
            .next()
            .is_some_and(|next| AUTO_PAIR_FOLLOWING_CLOSERS.contains(&next));
    if !positionally_allowed {
        return false;
    }

    let (open, close) = pair;
    if matches!((open, close), ('\'', '\'') | ('"', '"'))
        && is_r_raw_string_prefix(buffer, insertion_point)
    {
        return false;
    }
    close != open || !cursor_in_unclosed_delimiter(buffer, insertion_point, open)
}

#[derive(Default)]
struct DelimiterContext {
    in_single: bool,
    in_double: bool,
    in_backtick: bool,
    in_comment: bool,
    raw_string: Option<RawStringContext>,
}

#[derive(Clone, Copy)]
struct RawStringContext {
    close: char,
    quote: char,
    dashes: usize,
}

/// Check whether `cursor` is inside an unclosed same-character delimiter.
///
/// Single quotes, double quotes, and backticks are tracked independently so a
/// delimiter appearing inside another delimiter's region is treated as text.
/// Backslash escapes are honored only while inside a delimiter. This is a
/// lexical approximation, but it also tracks comments and R raw-string
/// delimiters so quotes in those regions cannot be mistaken for pair starts.
fn cursor_in_unclosed_delimiter(buffer: &str, cursor: usize, delimiter: char) -> bool {
    let context = delimiter_context(buffer, cursor);

    if let Some(raw) = context.raw_string
        && raw.quote == delimiter
    {
        return true;
    }

    match delimiter {
        '\'' => context.in_single,
        '"' => context.in_double,
        '`' => context.in_backtick,
        _ => false,
    }
}

fn delimiter_context(buffer: &str, cursor: usize) -> DelimiterContext {
    let mut in_single = false;
    let mut in_double = false;
    let mut in_backtick = false;
    let mut in_comment = false;
    let mut escaped = false;
    let mut raw_string: Option<RawStringContext> = None;
    let source = &buffer[..cursor];
    let mut index = 0;

    while index < source.len() {
        let ch = source[index..]
            .chars()
            .next()
            .expect("index is always on a character boundary");
        let ch_len = ch.len_utf8();

        if let Some(raw) = raw_string {
            if ch == raw.close && raw_string_ends_at(&source[index..], raw) {
                let suffix_len = raw.dashes + raw.quote.len_utf8();
                index += ch_len + suffix_len;
                raw_string = None;
                continue;
            }
            index += ch_len;
            continue;
        }

        if in_comment {
            if ch == '\n' {
                in_comment = false;
            }
            index += ch_len;
            continue;
        }

        if escaped {
            escaped = false;
            index += ch_len;
            continue;
        }

        if in_single {
            match ch {
                '\\' => escaped = true,
                '\'' => in_single = false,
                _ => {}
            }
            index += ch_len;
            continue;
        }
        if in_double {
            match ch {
                '\\' => escaped = true,
                '"' => in_double = false,
                _ => {}
            }
            index += ch_len;
            continue;
        }
        if in_backtick {
            match ch {
                '\\' => escaped = true,
                '`' => in_backtick = false,
                _ => {}
            }
            index += ch_len;
            continue;
        }

        if matches!(ch, 'r' | 'R')
            && raw_string_boundary(source, index)
            && let Some((raw, consumed)) = parse_raw_string_start(&source[index..])
        {
            // Skip the raw prefix and its opening delimiter. Quotes inside
            // the raw body are data, not ordinary R string delimiters.
            raw_string = Some(raw);
            index += consumed;
            continue;
        }

        match ch {
            '#' => in_comment = true,
            '\'' => in_single = true,
            '"' => in_double = true,
            '`' => in_backtick = true,
            _ => {}
        }
        index += ch_len;
    }

    DelimiterContext {
        in_single,
        in_double,
        in_backtick,
        in_comment,
        raw_string,
    }
}

fn raw_string_boundary(source: &str, index: usize) -> bool {
    source[..index]
        .chars()
        .next_back()
        .is_none_or(|previous| !previous.is_alphanumeric() && !matches!(previous, '_' | '.'))
}

fn parse_raw_string_start(source: &str) -> Option<(RawStringContext, usize)> {
    let bytes = source.as_bytes();
    if bytes.len() < 3 || !matches!(bytes[0], b'r' | b'R') {
        return None;
    }

    let quote = match bytes[1] {
        b'\'' => '\'',
        b'"' => '"',
        _ => return None,
    };
    let mut index = 2;
    while bytes.get(index) == Some(&b'-') {
        index += 1;
    }

    let (close, dashes) = match bytes.get(index) {
        Some(b'(') => (')', index - 2),
        Some(b'[') => (']', index - 2),
        Some(b'{') => ('}', index - 2),
        Some(b'|') => ('|', index - 2),
        _ => return None,
    };

    Some((
        RawStringContext {
            close,
            quote,
            dashes,
        },
        index + 1,
    ))
}

fn raw_string_ends_at(source: &str, raw: RawStringContext) -> bool {
    let mut index = raw.close.len_utf8();
    for _ in 0..raw.dashes {
        if source.get(index..).and_then(|rest| rest.as_bytes().first()) != Some(&b'-') {
            return false;
        }
        index += 1;
    }
    source.get(index..).and_then(|rest| rest.chars().next()) == Some(raw.quote)
}

fn is_r_raw_string_prefix(buffer: &str, insertion_point: usize) -> bool {
    let prefix = &buffer[..insertion_point];
    let Some((r_position, raw_prefix)) = prefix.char_indices().next_back() else {
        return false;
    };
    if !matches!(raw_prefix, 'r' | 'R') {
        return false;
    }

    if let Some(previous) = prefix[..r_position].chars().next_back()
        && (previous.is_alphanumeric() || matches!(previous, '_' | '.'))
    {
        return false;
    }

    let context = delimiter_context(buffer, insertion_point);
    !context.in_single && !context.in_double && !context.in_backtick && !context.in_comment
}

/// A delimiter that is open at some point of R source.
#[derive(Clone, Copy)]
enum OpenDelimiter {
    Bracket(char),
    Quote(char),
    RawString(RawStringContext),
}

impl OpenDelimiter {
    /// The character typed to close it, if a single character does.
    fn closer(self) -> Option<char> {
        match self {
            Self::Bracket(close) => Some(close),
            Self::Quote(quote) => Some(quote),
            Self::RawString(_) => None,
        }
    }
}

/// For each character of `closers`, the byte offset in `candidate` of the
/// character that closes it when `candidate` is inserted at `cursor`.
///
/// `closers` must close the innermost delimiters open at the cursor, in order.
/// The candidate is read as R source continuing `line[..cursor]`, so brackets
/// and quotes inside its strings, comments and special operators such as
/// `%in%` close nothing. Returns `None` whenever that reading is uncertain: at
/// the cursor inside a comment, a raw string or a special operator, when a
/// closer does not match its delimiter, when the candidate closes a bracket
/// with the wrong character or leaves a special operator unterminated, or when
/// it leaves a delimiter open.
pub(super) fn hint_closer_offsets(
    line: &str,
    cursor: usize,
    candidate: &str,
    closers: &str,
) -> Option<Vec<usize>> {
    let source = format!("{}{candidate}", line.get(..cursor)?);
    let mut stack: Vec<OpenDelimiter> = Vec::new();
    let mut in_comment = false;
    let mut escaped = false;
    // The stack depths at which the delimiters closed by `closers` start and
    // end, known once the scan reaches the cursor.
    let mut tracked = None;
    let mut offsets = Vec::new();
    let mut index = 0;

    loop {
        if tracked.is_none() {
            if index > cursor {
                // A token straddles the cursor.
                return None;
            }
            if index == cursor {
                if in_comment || escaped {
                    return None;
                }
                let count = closers.chars().count();
                let start = stack.len().checked_sub(count)?;
                let expected = stack[start..].iter().rev().map(|open| open.closer());
                if !expected.eq(closers.chars().map(Some)) {
                    return None;
                }
                if count == 0 {
                    return Some(offsets);
                }
                tracked = Some((start, stack.len()));
            }
        }
        let ch = source[index..].chars().next()?;
        let ch_len = ch.len_utf8();

        if in_comment {
            in_comment = ch != '\n';
            index += ch_len;
            continue;
        }
        if escaped {
            escaped = false;
            index += ch_len;
            continue;
        }

        let closed = match stack.last().copied() {
            Some(OpenDelimiter::RawString(raw)) => {
                if ch == raw.close && raw_string_ends_at(&source[index..], raw) {
                    index += ch_len + raw.dashes + raw.quote.len_utf8();
                    stack.pop();
                } else {
                    index += ch_len;
                }
                continue;
            }
            Some(OpenDelimiter::Quote(quote)) => {
                if ch == '\\' {
                    escaped = true;
                }
                ch == quote
            }
            top => {
                if matches!(ch, 'r' | 'R')
                    && raw_string_boundary(&source, index)
                    && let Some((raw, consumed)) = parse_raw_string_start(&source[index..])
                {
                    stack.push(OpenDelimiter::RawString(raw));
                    index += consumed;
                    continue;
                }
                if ch == '%' {
                    // A special operator such as `%in%` or `%)%` ends at the
                    // next `%` on its line; what it contains closes nothing.
                    let rest = &source[index + 1..];
                    let length = rest.find(['%', '\n'])?;
                    if !rest[length..].starts_with('%') {
                        return None;
                    }
                    index += 1 + length + 1;
                    continue;
                }
                match ch {
                    '#' => in_comment = true,
                    '\'' | '"' | '`' => stack.push(OpenDelimiter::Quote(ch)),
                    '(' => stack.push(OpenDelimiter::Bracket(')')),
                    '[' => stack.push(OpenDelimiter::Bracket(']')),
                    '{' => stack.push(OpenDelimiter::Bracket('}')),
                    ')' | ']' | '}' if top.and_then(OpenDelimiter::closer) != Some(ch) => {
                        return None;
                    }
                    _ => {}
                }
                matches!(ch, ')' | ']' | '}')
            }
        };

        if closed {
            stack.pop();
            if let Some((start, end)) = tracked.as_mut()
                && stack.len() < *end
            {
                // Only a closer for a delimiter open at the cursor counts;
                // later ones close what the hint opened itself.
                *end = stack.len();
                offsets.push(index - cursor);
                if stack.len() == *start {
                    return Some(offsets);
                }
            }
        }
        index += ch_len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delimiter_context_tracks_each_delimiter_independently() {
        assert!(cursor_in_unclosed_delimiter("'text", 5, '\''));
        assert!(!cursor_in_unclosed_delimiter(r#"'text""#, 6, '"'));
        assert!(cursor_in_unclosed_delimiter(r#""text"#, 5, '"'));
        assert!(!cursor_in_unclosed_delimiter(r#""text'"#, 6, '\''));
        assert!(cursor_in_unclosed_delimiter("`text", 5, '`'));
        assert!(!cursor_in_unclosed_delimiter("`text'", 6, '\''));
    }

    #[test]
    fn delimiter_context_honors_escapes_and_byte_cursor() {
        let escaped_double = r#"\"text\""#;
        assert!(cursor_in_unclosed_delimiter(
            escaped_double,
            escaped_double.len(),
            '"'
        ));

        let multibyte = r#""日"#;
        assert!(cursor_in_unclosed_delimiter(
            multibyte,
            multibyte.len(),
            '"'
        ));
        assert_eq!(multibyte.len(), 4, "cursor contract is a byte offset");
    }

    #[test]
    fn auto_pair_policy_allows_selection_wrap() {
        assert!(should_open_auto_pair("name", 2, ('(', ')'), Some(1..4)));
    }

    #[test]
    fn auto_pair_policy_requires_end_or_closer_without_selection() {
        assert!(!should_open_auto_pair("name", 2, ('(', ')'), None));
        assert!(should_open_auto_pair("name)", 4, ('(', ')'), None));
        assert!(should_open_auto_pair("name", 4, ('(', ')'), None));
    }

    #[test]
    fn auto_pair_policy_only_vetoes_same_delimiter_context() {
        assert!(!should_open_auto_pair("'text", 5, ('\'', '\''), None));
        assert!(should_open_auto_pair("'text", 5, ('"', '"'), None));
        assert!(should_open_auto_pair("'text", 5, ('(', ')'), None));
    }

    #[test]
    fn raw_string_prefix_suppresses_quote_pairing() {
        assert!(is_r_raw_string_prefix("r", 1));
        assert!(is_r_raw_string_prefix("R", 1));
        assert!(is_r_raw_string_prefix("x <- r", 6));
        assert!(is_r_raw_string_prefix("(r", 2));
        assert!(!is_r_raw_string_prefix("ar", 2));
        assert!(!is_r_raw_string_prefix("foo.r", 5));
        assert!(!is_r_raw_string_prefix("my_r", 4));

        assert!(!should_open_auto_pair("r", 1, ('"', '"'), None));
        assert!(!should_open_auto_pair("R", 1, ('\'', '\''), None));
        assert!(should_open_auto_pair("r", 1, ('`', '`'), None));
        assert!(should_open_auto_pair("r", 1, ('(', ')'), None));
    }

    #[test]
    fn raw_string_prefix_is_not_detected_inside_strings_or_comments() {
        assert!(!is_r_raw_string_prefix(r#""r"#, 2));
        assert!(!is_r_raw_string_prefix("'r", 2));
        assert!(!is_r_raw_string_prefix("`r", 2));
        assert!(!is_r_raw_string_prefix("# r", 3));
        assert!(!is_r_raw_string_prefix("x # r", 5));

        // Once the raw string has started, the closing quote is vetoed by the
        // raw-string context rather than treated as a new pair.
        let raw_body = r#"r"(text)"#;
        assert!(!should_open_auto_pair(
            raw_body,
            raw_body.len(),
            ('"', '"'),
            None
        ));
    }

    #[test]
    fn raw_string_context_allows_internal_quotes_and_dashed_delimiters() {
        for (body, quote) in [
            (r#"r"(hello "world")"#, '"'),
            (r#"r'---(hello "world")---"#, '\''),
            (r#"r"[hello "world"]"#, '"'),
            (r#"r"{hello "world"}"#, '"'),
            (r#"r"|hello "world"|"#, '"'),
        ] {
            assert!(
                cursor_in_unclosed_delimiter(body, body.len(), quote),
                "raw body should keep its matching quote open: {body}"
            );
            assert!(!should_open_auto_pair(
                body,
                body.len(),
                (quote, quote),
                None
            ));
        }

        let complete = r#"r"---(hello "world")---""#;
        assert!(!cursor_in_unclosed_delimiter(complete, complete.len(), '"'));
        assert!(should_open_auto_pair(
            complete,
            complete.len(),
            ('"', '"'),
            None
        ));

        let complete_pipe = r#"r"|hello "world"|""#;
        assert!(!cursor_in_unclosed_delimiter(
            complete_pipe,
            complete_pipe.len(),
            '"'
        ));
        assert!(should_open_auto_pair(
            complete_pipe,
            complete_pipe.len(),
            ('"', '"'),
            None
        ));
    }

    #[test]
    fn auto_pair_policy_allows_bracket_pairs_at_buffer_end() {
        for pair in [('(', ')'), ('[', ']'), ('{', '}')] {
            assert!(should_open_auto_pair("text", 4, pair, None));
        }
    }

    /// Split `buffer` at `|`, which marks the cursor; the rest is the closers.
    fn closer_offsets(buffer: &str, candidate: &str) -> Option<Vec<usize>> {
        let cursor = buffer.find('|').unwrap();
        let line = buffer.replacen('|', "", 1);
        hint_closer_offsets(&line, cursor, candidate, &line[cursor..])
    }

    #[test]
    fn hint_closes_the_auto_pair_closers_in_order() {
        assert_eq!(closer_offsets("f(gs|)", "ub(x))"), Some(vec![5]));
        assert_eq!(closer_offsets("list(c(1|))", ", 2), 3)"), Some(vec![3, 7]));
        assert_eq!(closer_offsets(r#"x[[|]]"#, r#""a"]]"#), Some(vec![3, 4]));
        assert_eq!(
            closer_offsets(
                r#"{|}"#,
                r#"
  x
}"#
            ),
            Some(vec![5])
        );
        assert_eq!(
            closer_offsets(
                r#"f(
  g(|))"#,
                r#"1), 2)"#
            ),
            Some(vec![1, 5])
        );
    }

    #[test]
    fn hint_closers_in_strings_and_comments_close_nothing() {
        assert_eq!(
            closer_offsets("paste(|)", r#""(", ")", x)"#),
            Some(vec![11])
        );
        assert_eq!(
            closer_offsets(
                r#"f(|)"#,
                r#"x # )
)"#
            ),
            Some(vec![6])
        );
        assert_eq!(closer_offsets("f(|)", "x # )"), None);
        assert_eq!(closer_offsets("f(|)", r#"r"(x))", y)"#), Some(vec![10]));
        assert_eq!(closer_offsets("f(|)", r#"r"-[)]-")"#), Some(vec![8]));
        assert_eq!(closer_offsets("f(|)", r#"'a\')', 1)"#), Some(vec![9]));
    }

    #[test]
    fn hint_closes_quotes_open_at_the_cursor() {
        assert_eq!(
            closer_offsets(r#"paste("ab|")"#, r#"c", x)"#),
            Some(vec![1, 5])
        );
        assert_eq!(
            closer_offsets(r#"f("a|")"#, r#"\"b", 1)"#),
            Some(vec![3, 7])
        );
        assert_eq!(closer_offsets("`my var|`", "`"), Some(vec![0]));
        assert_eq!(closer_offsets("`my var|`", "s`"), Some(vec![1]));
        assert_eq!(closer_offsets("f('it|')", r#"s"', 2)"#), Some(vec![2, 6]));
    }

    #[test]
    fn hint_records_only_the_closers_after_the_cursor() {
        // The bracket opened by `h(` closes before the outer closer.
        assert_eq!(
            closer_offsets(r#"f(g(|))"#, r#"1), h(2))"#),
            Some(vec![1, 8])
        );
        assert_eq!(
            closer_offsets(r#"f(g(|))"#, r#"1), h(i(2), 3))"#),
            Some(vec![1, 14])
        );
    }

    #[test]
    fn hint_closers_in_special_operators_close_nothing() {
        assert_eq!(closer_offsets(r#"f(|)"#, r#"x %)% y)"#), Some(vec![7]));
        assert_eq!(closer_offsets(r#"f(|)"#, r#"5 %% 2)"#), Some(vec![6]));
        assert_eq!(closer_offsets(r#"f(x %in|)"#, r#"% y)"#), None);
        assert_eq!(closer_offsets(r#"f(|)"#, r#"x %) y"#), None);
        assert_eq!(
            closer_offsets(
                r#"f(|)"#,
                r#"x %)
)"#
            ),
            None
        );
    }

    #[test]
    fn hint_offsets_are_byte_offsets() {
        assert_eq!(closer_offsets(r#"f(|)"#, r#""あ")"#), Some(vec![5]));
        assert_eq!(closer_offsets(r#"f("é|")"#, r#"à")"#), Some(vec![2, 3]));
    }

    #[test]
    fn hint_is_refused_when_closing_is_uncertain() {
        // The hint leaves a delimiter open.
        assert_eq!(closer_offsets("f(|)", "g(x"), None);
        assert_eq!(closer_offsets("f(g(|))", "x)"), None);
        assert_eq!(closer_offsets("f(|)", r#""x"#), None);
        // The hint closes a bracket with the wrong character.
        assert_eq!(closer_offsets("f(|)", "x]"), None);
        // The closers do not close what is open at the cursor.
        assert_eq!(closer_offsets("f(|]", "x]"), None);
        assert_eq!(closer_offsets("x)|)", ")"), None);
        // The cursor is inside a comment or a raw string.
        assert_eq!(closer_offsets("# f(|)", "x)"), None);
        assert_eq!(closer_offsets(r#"r"(a|)""#, r#"b)""#), None);
        // A backslash at the cursor escapes the first character of the hint.
        assert_eq!(closer_offsets(r#"f("a\|")"#, r#""", 1)"#), None);
    }
}
