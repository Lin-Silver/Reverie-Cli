use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolSelector {
    pub raw: String,
    pub declared_tool: String,
    pub tool: String,
    /// Exact source permission predicate; the unified host matcher must enforce it per call.
    pub argument_pattern: Option<String>,
}
#[derive(Clone, Debug)]
pub struct ToolPolicy {
    /// Candidate exposure ceiling only; allow/deny and host alias predicates remain mandatory.
    pub tools: BTreeSet<String>,
    pub allow: Option<Vec<ToolSelector>>,
    pub deny: Vec<ToolSelector>,
}

fn split(value: &str) -> Result<Vec<String>> {
    let mut output = Vec::new();
    let mut start = None;
    let mut depth = 0_u32;
    for (index, character) in value.char_indices() {
        if character.is_control() {
            return Err("Unsupported control character in a tool selector.".into());
        }
        if character == '(' {
            depth = depth
                .checked_add(1)
                .ok_or("Tool selector nesting overflow.")?;
        }
        if character == ')' {
            depth = depth
                .checked_sub(1)
                .ok_or("Unmatched tool selector parenthesis.")?;
        }
        if depth == 0 && (character == ',' || character.is_whitespace()) {
            if let Some(start) = start.take() {
                output.push(value[start..index].into());
            }
        } else {
            start.get_or_insert(index);
        }
    }
    if depth != 0 {
        return Err("Unmatched tool selector parenthesis.".into());
    }
    if let Some(start) = start {
        output.push(value[start..].into());
    }
    Ok(output)
}
fn entries(value: &Value) -> Result<Vec<String>> {
    let result = if let Some(value) = value.as_str() {
        split(value)?
    } else {
        value
            .as_array()
            .ok_or("Tool selectors must be strings or string arrays.")?
            .iter()
            .map(|value| {
                let value = value
                    .as_str()
                    .ok_or("Tool selectors must contain strings.")?;
                split(value)
            })
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect()
    };
    if result.len() > 1024 || result.iter().any(|entry| entry.len() > 4096) {
        return Err("Tool selector list is too large.".into());
    }
    Ok(result)
}
fn glob(pattern: &str, value: &str) -> bool {
    let parts = pattern.split('*').collect::<Vec<_>>();
    if parts.len() == 1 {
        return pattern == value;
    }
    let mut remaining = value;
    for (index, part) in parts.iter().enumerate() {
        if index == 0 {
            let Some(rest) = remaining.strip_prefix(part) else {
                return false;
            };
            remaining = rest;
        } else if index == parts.len() - 1 {
            return remaining.ends_with(part);
        } else if let Some(position) = remaining.find(part) {
            remaining = &remaining[position + part.len()..];
        } else {
            return false;
        }
    }
    true
}
fn parse(value: &Value, scope: &ComponentScope) -> Result<Vec<ToolSelector>> {
    let mut output = Vec::new();
    for raw in entries(value)? {
        let (declared, argument_pattern) = if let Some(start) = raw.find('(') {
            let pattern = raw[start + 1..]
                .strip_suffix(')')
                .filter(|pattern| !pattern.is_empty())
                .ok_or("A parameterized tool selector needs a nonempty closed predicate.")?;
            (&raw[..start], Some(pattern.to_owned()))
        } else {
            (raw.as_str(), None)
        };
        if declared.is_empty()
            || declared.chars().any(|character| {
                !(character.is_ascii_alphanumeric() || "_.*:/-".contains(character))
            })
        {
            return Err("Unsupported tool selector name syntax.".into());
        }
        let candidates = scope
            .available_tools
            .iter()
            .map(|tool| (tool.as_str(), tool.as_str()))
            .chain(
                scope
                    .aliases
                    .iter()
                    .map(|(alias, native)| (alias.as_str(), native.as_str())),
            )
            .filter(|(name, _)| glob(declared, name))
            .collect::<BTreeSet<_>>();
        for (_, tool) in candidates {
            output.push(ToolSelector {
                raw: raw.clone(),
                declared_tool: declared.into(),
                tool: tool.into(),
                argument_pattern: argument_pattern.clone(),
            });
        }
    }
    output.sort_by(|left, right| (&left.tool, &left.raw).cmp(&(&right.tool, &right.raw)));
    output.dedup();
    Ok(output)
}
fn restriction<'a>(configuration: &'a Value, names: &[&str]) -> Result<Option<&'a Value>> {
    let values = names
        .iter()
        .filter_map(|name| configuration.get(*name))
        .collect::<Vec<_>>();
    if values.windows(2).any(|pair| pair[0] != pair[1]) {
        return Err("Conflicting spellings of a component tool restriction.".into());
    }
    Ok(values.first().copied())
}
pub(super) fn compile(
    configuration: &Value,
    agent: bool,
    scope: &ComponentScope,
) -> Result<ToolPolicy> {
    check_scope(scope)?;
    let allow = restriction(
        configuration,
        if agent {
            &["tools", "allowed-tools", "allowed_tools"]
        } else {
            &["allowed-tools", "allowed_tools"]
        },
    )?
    .map(|value| parse(value, scope))
    .transpose()?;
    let deny = restriction(
        configuration,
        if agent {
            &["disallowedTools", "disallowed-tools", "disallowed_tools"]
        } else {
            &["disallowed-tools", "disallowed_tools"]
        },
    )?
    .map(|value| parse(value, scope))
    .transpose()?
    .unwrap_or_default();
    let mut tools = allow.as_ref().map_or_else(
        || scope.available_tools.clone(),
        |allow| allow.iter().map(|selector| selector.tool.clone()).collect(),
    );
    for selector in deny
        .iter()
        .filter(|selector| selector.argument_pattern.is_none())
    {
        tools.remove(&selector.tool);
    }
    Ok(ToolPolicy { tools, allow, deny })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scope() -> ComponentScope {
        ComponentScope {
            mode: "writer".into(),
            available_tools: BTreeSet::from(["read_file".into(), "command_exec".into()]),
            aliases: BTreeMap::from([
                ("Read".into(), "read_file".into()),
                ("Bash".into(), "command_exec".into()),
            ]),
            hook_events: BTreeSet::new(),
        }
    }
    #[test]
    fn selectors_keep_argument_predicates_and_only_intersect_available_tools() {
        let policy = compile(&json!({"allowed-tools":"Read, Bash(git log *), Bash(echo a,b)","disallowed-tools":"Bash(git push *)"}), false, &scope()).unwrap();
        assert_eq!(policy.tools, scope().available_tools);
        let allow = policy.allow.unwrap();
        assert!(allow.iter().any(|rule| rule.tool == "command_exec"
            && rule.argument_pattern.as_deref() == Some("git log *")));
        assert!(
            allow
                .iter()
                .any(|rule| rule.argument_pattern.as_deref() == Some("echo a,b"))
        );
        assert_eq!(
            policy.deny[0].argument_pattern.as_deref(),
            Some("git push *")
        );
    }
    #[test]
    fn empty_lists_deny_names_and_bad_aliases_cannot_add_permissions() {
        assert!(
            compile(&json!({"allowed-tools":[]}), false, &scope())
                .unwrap()
                .tools
                .is_empty()
        );
        let policy = compile(
            &json!({"tools":["Read","unavailable"],"disallowedTools":"Read"}),
            true,
            &scope(),
        )
        .unwrap();
        assert!(policy.tools.is_empty());
        let mut bad = scope();
        bad.aliases.insert("Write".into(), "write_file".into());
        assert!(compile(&json!({}), false, &bad).is_err());
        assert!(compile(&json!({"allowed-tools":"Bash(git *"}), false, &scope()).is_err());
    }
}
