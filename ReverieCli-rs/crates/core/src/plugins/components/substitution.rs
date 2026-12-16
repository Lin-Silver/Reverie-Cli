use crate::Result;
use serde_json::Value;

pub(super) fn arguments(body: &str, arguments: &str) -> Result<String> {
    substitute_arguments(body, arguments, &[])
}

pub(super) fn names(configuration: &Value) -> Result<Vec<String>> {
    let names = match configuration {
        Value::Null => Vec::new(),
        Value::String(value) => value.split_whitespace().map(str::to_owned).collect(),
        Value::Array(values) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .map(str::to_owned)
                    .ok_or("Named arguments must be strings.")
            })
            .collect::<std::result::Result<Vec<_>, _>>()?,
        _ => {
            return Err(
                "Named arguments must be a space-separated string or a list of names.".into(),
            );
        }
    };
    let mut used = std::collections::BTreeSet::new();
    for name in &names {
        let mut characters = name.chars();
        if !characters
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
            || !characters.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            || name == "ARGUMENTS"
            || !used.insert(name)
        {
            return Err(
                "Named arguments require unique identifiers and cannot use ARGUMENTS.".into(),
            );
        }
    }
    Ok(names)
}

pub(super) fn named_arguments(body: &str, arguments: &str, names: &[String]) -> Result<String> {
    if names.is_empty() {
        return self::arguments(body, arguments);
    }
    substitute_arguments(body, arguments, names)
}

fn substitute_arguments(body: &str, arguments: &str, names: &[String]) -> Result<String> {
    let indexed = shlex::split(arguments).ok_or("Command arguments contain unmatched quoting.")?;
    let mut output = String::new();
    let mut received = false;
    let mut position = 0;
    while position < body.len() {
        let escaped = body.as_bytes()[position] == b'\\'
            && (position == 0 || body.as_bytes()[position - 1] != b'\\')
            && body.as_bytes().get(position + 1) == Some(&b'$');
        let token_start = position + usize::from(escaped);
        if let Some((end, index)) = placeholder(body, token_start, names) {
            if escaped {
                output.push_str(&body[token_start..end]);
            } else if let Some(index) = index {
                if let Some(argument) = indexed.get(index) {
                    output.push_str(argument);
                    received = true;
                } else {
                    output.push_str(&body[position..end]);
                }
            } else {
                output.push_str(arguments);
                received = true;
            }
            position = end;
        } else {
            let character = body[position..].chars().next().unwrap();
            output.push(character);
            position += character.len_utf8();
        }
    }
    if !received && !arguments.is_empty() {
        output.push_str("\n\nARGUMENTS: ");
        output.push_str(arguments);
    }
    Ok(output)
}

fn placeholder(body: &str, start: usize, names: &[String]) -> Option<(usize, Option<usize>)> {
    let rest = body.get(start..)?.strip_prefix('$')?;
    if let Some(index) = rest.strip_prefix("ARGUMENTS[") {
        let digits = index.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && index.as_bytes().get(digits) == Some(&b']') {
            return Some((start + 12 + digits, Some(index[..digits].parse().ok()?)));
        }
        return None;
    }
    if let Some(after) = rest.strip_prefix("ARGUMENTS")
        && after
            .as_bytes()
            .first()
            .is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
    {
        return Some((start + 10, None));
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        let length = rest
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        let index = names.iter().position(|name| name == &rest[..length])?;
        return Some((start + 1 + length, Some(index)));
    }
    Some((start + 1 + digits, Some(rest[..digits].parse().ok()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_indexed_literal_and_substituted_once() {
        let actual = arguments(
            "All=$ARGUMENTS; first=$0; second=$ARGUMENTS[1]; absent=$9; literal=\\$0",
            "\"hello world\" '$ARGUMENTS $0'",
        )
        .unwrap();
        assert_eq!(
            actual,
            "All=\"hello world\" '$ARGUMENTS $0'; first=hello world; second=$ARGUMENTS $0; absent=$9; literal=$0"
        );
    }

    #[test]
    fn arguments_are_appended_if_no_placeholder_receives_them() {
        assert_eq!(
            arguments("No placeholders", "  中文 🙂  ").unwrap(),
            "No placeholders\n\nARGUMENTS:   中文 🙂  "
        );
        assert_eq!(
            arguments("Missing $8", "one").unwrap(),
            "Missing $8\n\nARGUMENTS: one"
        );
        assert_eq!(arguments("Empty $ARGUMENTS", "").unwrap(), "Empty ");
    }

    #[test]
    fn shell_syntax_stays_literal_and_bad_quoting_is_reported() {
        assert_eq!(
            arguments("Task=$0", "'$(danger) `literal`'").unwrap(),
            "Task=$(danger) `literal`"
        );
        assert!(arguments("Task=$0", "'unterminated").is_err());
    }
}
