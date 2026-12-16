//! Local, diagnostic-only schema traversal using the compiler's dialect and resolver.
use super::{keywords, resolve_base_uri, Context, Location, Registry, Resolver, VocabularySet};
use ahash::{AHashMap, AHashSet};
use referencing::{Draft, ResourceRef, Uri};
use serde_json::{Map, Value};
use std::sync::Arc;

/// Apply `accept` only to schema objects, including the targets of local references.
/// An unresolved edge leaves other branches available for inspection. Never use the
/// outcome in place of building the original schema with the strict offline compiler.
#[must_use]
pub fn inspect_schema_objects(
    schema: &Value,
    mut accept: impl FnMut(&Map<String, Value>) -> bool,
) -> bool {
    let resource = ResourceRef::from_contents(schema);
    let requested = resolve_base_uri(None, resource.id());
    let valid_base = requested.is_ok();
    let base = requested.unwrap_or_else(|_| super::DEFAULT_BASE.clone());
    Registry::with_local_index(base, resource, |resolver, _issues| {
        let options = crate::options().offline();
        let draft = resource.draft();
        let ctx = Context::new(
            &options,
            resolver.clone(),
            resolver.find_vocabularies(draft, schema),
            draft,
            Location::new(),
            0,
        );
        let root = ctx.at_root(resource);
        let resolved = valid_base && root.is_ok();
        visit(schema, root.unwrap_or(ctx), resolved, &mut accept)
    })
}

// Both dynamic and recursive lookups choose the outermost matching scope.
// Keeping only the outermost occurrence of each URI preserves that choice even
// when more scopes are pushed, and makes the state finite on resource cycles.
fn scope(resolver: &Resolver<'_>) -> Vec<Uri<String>> {
    let mut scopes: Vec<_> = resolver.dynamic_scope().iter().cloned().collect();
    scopes.reverse();
    let mut seen = AHashSet::new();
    scopes.retain(|uri| seen.insert(uri.clone()));
    scopes
}

#[derive(PartialEq, Eq, Hash)]
struct Position {
    node: *const Value,
    base: Arc<Uri<String>>,
    draft: Draft,
    scope: Vec<Uri<String>>,
    resolved: bool,
}

fn visit<'a>(
    schema: &'a Value,
    root: Context<'a>,
    resolved: bool,
    accept: &mut impl FnMut(&Map<String, Value>) -> bool,
) -> bool {
    let mut visited: AHashMap<Position, Vec<VocabularySet>> = AHashMap::new();
    let mut pending = vec![(schema, root, resolved)];
    while let Some((node, ctx, resolved)) = pending.pop() {
        let Some(object) = node.as_object() else {
            continue;
        };
        let key = Position {
            node,
            base: ctx.resolver().base_uri(),
            draft: ctx.draft(),
            scope: scope(ctx.resolver()),
            resolved,
        };
        let sets = visited.entry(key).or_default();
        if sets.contains(&ctx.vocabularies) {
            continue;
        }
        sets.push(ctx.vocabularies.clone());
        if !accept(object) {
            return false;
        }

        let ref_only = !ctx.supports_adjacent_validation() && object.contains_key("$ref");
        for (name, value) in object {
            let key = name.as_str();
            if ref_only && key != "$ref" {
                continue;
            }
            let active = match key {
                "definitions" | "$defs" => ctx.draft().is_known_keyword(key),
                "then" | "else" => {
                    object.contains_key("if") && keywords::get_for_draft(&ctx, "if").is_some()
                }
                "if" if !object.contains_key("then") && !object.contains_key("else") => false,
                "additionalItems" if !object.get("items").is_some_and(Value::is_array) => false,
                _ => keywords::get_for_draft(&ctx, key).is_some(),
            };
            if !active {
                continue;
            }
            if matches!(key, "$ref" | "$dynamicRef" | "$recursiveRef") {
                let Some(reference) = value.as_str() else {
                    continue;
                };
                if !resolved || (!reference.is_empty() && !reference.starts_with('#')) {
                    continue;
                }
                let target = if key == "$recursiveRef" {
                    ctx.resolve_reference_uri(reference)
                        .and_then(|_| ctx.lookup_recursive_reference())
                } else if reference.is_empty() {
                    continue;
                } else {
                    ctx.resolve_ref_target(reference, key == "$dynamicRef", |_| Location::new())
                        .map(|(_, target)| target)
                };
                if let Ok(target) = target {
                    let (contents, resolver, draft) = target.into_inner();
                    if key != "$recursiveRef" && std::ptr::eq(contents, node) {
                        continue;
                    }
                    // The pointer walk has already settled the base and draft. Do
                    // not reapply an ID or detect a dialect on promoted data.
                    let mut next = ctx.clone();
                    next.vocabularies = resolver.find_vocabularies(draft, contents);
                    next.resolver = resolver;
                    next.draft = draft;
                    pending.push((contents, next, true));
                }
                continue;
            }

            let mut descend = |child: &'a Value| {
                if !child.is_object() {
                    return;
                }
                let resource = ctx.as_resource_ref(child);
                match ctx.in_subresource(resource) {
                    Ok(next) => pending.push((child, next, resolved)),
                    Err(_) => {
                        // The node remains a schema. Don't resolve its fragments
                        // against the parent after its own ID failed to resolve.
                        let mut next = ctx.clone();
                        if resource.draft() != ctx.draft() {
                            next.draft = resource.draft();
                            next.vocabularies = ctx.resolver().find_vocabularies(next.draft, child);
                        }
                        pending.push((child, next, false));
                    }
                }
            };
            match (key, value) {
                (
                    "definitions" | "$defs" | "properties" | "patternProperties" | "dependencies"
                    | "dependentSchemas",
                    Value::Object(members),
                ) => members.values().for_each(descend),
                ("items" | "prefixItems" | "allOf" | "anyOf" | "oneOf", Value::Array(items)) => {
                    items.iter().for_each(descend);
                }
                (
                    "items"
                    | "additionalItems"
                    | "additionalProperties"
                    | "propertyNames"
                    | "contains"
                    | "not"
                    | "if"
                    | "then"
                    | "else"
                    | "unevaluatedItems"
                    | "unevaluatedProperties"
                    | "contentSchema",
                    _,
                ) => descend(value),
                _ => {}
            }
        }
    }
    true
}
