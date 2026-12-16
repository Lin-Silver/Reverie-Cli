use serde_json::{Value, json};

pub(crate) fn schema_context_cases(
    ok: impl Fn(&Value, &[Value], &[Value]),
    policy: impl Fn(&Value),
    compilation: impl Fn(&Value),
) {
    // Run the rest of the matrix even if an earlier assertion fails. Only
    // synthetic fixtures are printed, and any failed case fails this test.
    let failures = std::cell::Cell::new(0);
    let check = |case: &str, s: &Value, verify: &dyn Fn()| {
        let passed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(verify)).is_ok();
        eprintln!("schema case {case} passed={passed} {s}");
        if !passed {
            failures.set(failures.get() + 1);
        }
    };
    let ok = |s: &Value, yes: &[Value], no: &[Value]| check("instances", s, &|| ok(s, yes, no));
    let policy = |s: &Value| check("policy", s, &|| policy(s));
    let compilation = |s: &Value| check("compilation", s, &|| compilation(s));

    // Container member names are literal, for both modern and legacy definitions.
    for (draft, definitions) in [
        ("https://json-schema.org/draft/2020-12/schema", "$defs"),
        ("http://json-schema.org/draft-07/schema#", "definitions"),
    ] {
        for name in ["$ref", "$dynamicRef", "$recursiveRef"] {
            let s = json!({
                "$schema": draft,
                "type": "object",
                (definitions): {(name): {"type": "integer"}},
                "properties": {
                    (name): {"$ref": format!("#/{definitions}/{name}")}
                },
                "required": [name],
                "additionalProperties": false
            });
            ok(
                &s,
                &[json!({(name): 4})],
                &[
                    json!({(name): "4"}),
                    json!({}),
                    json!({(name): 4, "extra": 1}),
                ],
            );

            // Invalid schema VALUES under literal names are compilation failures,
            // not policy failures caused by the names themselves.
            compilation(&json!({
                "$schema": draft,
                "type": "object",
                "properties": {(name): 17}
            }));
            compilation(&json!({
                "$schema": draft,
                "type": "object",
                (definitions): {(name): 17}
            }));
        }
    }

    // Supported annotation/instance-literal positions, under pinned default 2020-12.
    let literal = json!({
        "value": 4,
        "$ref": "https://annotation.invalid/data",
        "$dynamicRef": 12,
        "$recursiveRef": {"keep": true}
    });
    for keyword in ["default", "examples", "const", "enum"] {
        let mut s = json!({
            "type": "object",
            "required": ["value"],
            "properties": {"value": {"type": "integer"}}
        });
        s[keyword] = if matches!(keyword, "examples" | "enum") {
            json!([literal.clone()])
        } else {
            literal.clone()
        };
        let mut yes = vec![literal.clone()];
        let mut no = vec![json!({"value": "4"}), json!({})];
        if matches!(keyword, "default" | "examples") {
            yes.push(json!({"value": 9})); // These annotations do not constrain equality.
        } else {
            no.push(json!({"value": 9})); // const/enum must still constrain equality.
        }
        ok(&s, &yes, &no);
    }

    // A reference promotes otherwise-data contents into a schema; include a
    // second local reference so actual target traversal is exercised.
    for (keyword, pointer) in [("default", "#/default"), ("examples", "#/examples/0")] {
        let target = json!({"$ref": "#/$defs/n"});
        let mut s = json!({
            "type": "object",
            "required": ["value"],
            "$defs": {"n": {"type": "integer", "minimum": 0}},
            "properties": {"value": {"$ref": pointer}}
        });
        s[keyword] = if keyword == "examples" {
            json!([target])
        } else {
            target
        };
        ok(
            &s,
            &[json!({"value": 4})],
            &[json!({"value": "4"}), json!({"value": -1}), json!({})],
        );
    }

    // Every reserved spelling is checked at the actual promoted schema node.
    // An independent preparation failure must not mask its exact policy error.
    for (annotation, pointer) in [("default", "#/default"), ("examples", "#/examples/0")] {
        for word in ["$ref", "$dynamicRef", "$recursiveRef"] {
            for value in [
                json!("https://annotation.invalid/schema"),
                json!("file:///not-a-schema.json"),
                json!("../external.json"),
                json!(" #/not-a-fragment"),
                json!(null),
                json!(12),
                json!(false),
                json!({}),
                json!([]),
            ] {
                let target = json!({(word): value});
                let mut s = json!({
                    "type": "object",
                    "properties": {"value": {"$ref": pointer}}
                });
                s[annotation] = if annotation == "examples" {
                    json!([target])
                } else {
                    target
                };
                policy(&s);
                s["allOf"] = json!([{"$ref": "#/unavailable"}]);
                s["unavailable"] = json!({
                    "$id": "https://scope.invalid/unindexed",
                    "$ref": ""
                });
                policy(&s);
            }
        }
    }

    // Pointer ancestors are still data; only the reached leaf becomes a schema.
    ok(
        &json!({
            "type": "object",
            "required": ["value"],
            "default": {
                "$ref": "https://annotation.invalid/ancestor",
                "leaf": {"type": "integer"}
            },
            "properties": {"value": {"$ref": "#/default/leaf"}}
        }),
        &[json!({"value": 4})],
        &[json!({"value": "4"}), json!({})],
    );

    // Percent decoding, pointer unescaping and transitive promotion must use
    // the real resolver. The neighboring unreferenced object remains data.
    for pointer in ["#/default/a~1b~0c", "#/%64efault/a~1b~0c"] {
        let mut s = json!({
            "type": "object",
            "required": ["value"],
            "default": {
                "a/b~c": {"$ref": "#/examples/0"},
                "unused": {"$ref": "https://annotation.invalid/unreferenced"}
            },
            "examples": [{"type": "integer"}],
            "properties": {"value": {"$ref": pointer}}
        });
        ok(
            &s,
            &[json!({"value": 4})],
            &[json!({"value": "4"}), json!({})],
        );
        for word in ["$ref", "$dynamicRef", "$recursiveRef"] {
            s["examples"][0] = json!({(word): "https://annotation.invalid/reached"});
            policy(&s);
        }
    }

    // Annotation promotion retains the lookup's Draft 7 context. A $schema
    // on this data target must not activate its otherwise-inactive dynamic edge.
    ok(
        &json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "type": "object",
            "required": ["value"],
            "default": {
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "$dynamicRef": "#/examples/0",
                "type": "integer"
            },
            "examples": [{"$ref": "https://annotation.invalid/inactive-edge"}],
            "properties": {"value": {"$ref": "#/default"}}
        }),
        &[json!({"value": 4})],
        &[json!({"value": "4"}), json!({})],
    );

    // HTTP resource identity is allowed; absolute reference spelling is not,
    // even when it identifies an already-bundled target.
    let http = json!({
        "$id": "https://resource.invalid/root",
        "type": "object",
        "required": ["value"],
        "$defs": {"n": {"type": "integer"}},
        "properties": {"value": {"$ref": "#/$defs/n"}}
    });
    ok(
        &http,
        &[json!({"value": 3})],
        &[json!({"value": "3"}), json!({})],
    );
    let mut absolute = http.clone();
    absolute["properties"]["value"]["$ref"] = json!("https://resource.invalid/root#/$defs/n");
    policy(&absolute);

    // Lexical policy applies to all three spellings at confirmed schema nodes,
    // including draft-inactive spellings.
    for word in ["$ref", "$dynamicRef", "$recursiveRef"] {
        for value in [
            json!("https://reference.invalid/schema"),
            json!("file:///not-a-schema.json"),
            json!("../external.json"),
            json!(" #/not-a-fragment"),
            json!(null),
            json!(12),
            json!(false),
            json!({}),
            json!([]),
        ] {
            policy(&json!({
                "type": "object",
                "properties": {"value": {(word): value}}
            }));
        }
    }

    // Allowed fragment spelling does not make inactive references active.
    for word in ["$dynamicRef", "$recursiveRef"] {
        ok(
            &json!({
                "$schema": "http://json-schema.org/draft-07/schema#",
                "type": "object",
                (word): "#unregistered",
                "required": ["value"],
                "properties": {"value": {"type": "integer"}}
            }),
            &[json!({"value": 4})],
            &[json!({"value": "4"}), json!({})],
        );
    }

    // Genuine dynamic/recursive rebinding, context-sensitive target reuse, and
    // consuming cycles. All actual reference spellings remain fragments.
    for (draft, anchor, anchor_value, reference, fragment) in [
        (
            "https://json-schema.org/draft/2020-12/schema",
            "$dynamicAnchor",
            json!("node"),
            "$dynamicRef",
            "#node",
        ),
        (
            "https://json-schema.org/draft/2019-09/schema",
            "$recursiveAnchor",
            json!(true),
            "$recursiveRef",
            "#",
        ),
    ] {
        let s = json!({
            "$schema": draft,
            "$id": "https://scope.invalid/root",
            "type": "object",
            "required": ["plain", "strict"],
            "properties": {
                "plain": {"$ref": "#/$defs/strict/$defs/base"},
                "strict": {"$ref": "#/$defs/strict"}
            },
            "$defs": {
                "strict": {
                    "$id": "strict/",
                    (anchor): anchor_value,
                    "$ref": "#/$defs/base",
                    "required": ["tag"],
                    "$defs": {
                        "base": {
                            "$id": "base/",
                            (anchor): anchor_value,
                            "type": "object",
                            "properties": {"child": {(reference): fragment}}
                        }
                    }
                }
            }
        });
        ok(
            &s,
            &[json!({
                "plain": {"child": {"child": {}}},
                "strict": {"tag": 1, "child": {"tag": 2, "child": {"tag": 3}}}
            })],
            &[
                json!({
                    "plain": {"child": {}},
                    "strict": {"tag": 1, "child": {}}
                }),
                json!({
                    "plain": {},
                    "strict": {"tag": 1, "child": {"tag": 2, "child": {}}}
                }),
                json!({
                    "plain": {"child": 7},
                    "strict": {"tag": 1}
                }),
            ],
        );
    }

    // Ordinary mutual recursion consumes an instance property on every cycle.
    ok(
        &json!({
            "type": "object",
            "$ref": "#/$defs/a",
            "$defs": {
                "a": {
                    "type": "object",
                    "properties": {
                        "n": {"type": "integer"},
                        "next": {"$ref": "#/$defs/b"}
                    }
                },
                "b": {
                    "type": "object",
                    "properties": {
                        "n": {"type": "integer"},
                        "next": {"$ref": "#/$defs/a"}
                    }
                }
            }
        }),
        &[json!({"n": 1, "next": {"n": 2, "next": {"n": 3}}})],
        &[json!({"n": 1, "next": {"n": 2, "next": {"n": "3"}}})],
    );

    // Empty/direct-self references must not discard ordinary 2020-12 assertions.
    for reference in ["", "#"] {
        ok(
            &json!({
                "$schema": "https://json-schema.org/draft/2020-12/schema",
                "$ref": reference,
                "type": "object",
                "required": ["value"],
                "properties": {"value": {"type": "integer"}}
            }),
            &[json!({"value": 4})],
            &[json!({"value": "4"}), json!({})],
        );
    }

    // Ordinary compilation failures, deliberately below the plugin's
    // root-type normalization boundary.
    compilation(&json!({"properties": {"value": {"type": "unknown"}}}));
    compilation(&json!({"properties": {"value": {"$ref": "#/missing"}}}));
    compilation(&json!({"required": [12]}));

    // Same failed URI, different originating member: permitted empty spelling
    // remains C. Matching unreferenced annotation bytes cannot turn it into P.
    let uri = "https://scope.invalid/unindexed";
    let mut collision = json!({
        "type": "object",
        "default": {"$id": uri, "$ref": ""},
        "examples": [{"$ref": uri}],
        "properties": {"value": {"$ref": "#/default"}}
    });
    compilation(&collision);
    collision["default"] = json!({"$ref": uri});
    policy(&collision);

    // This separate unchanged strict-registry limitation is not an exact-policy
    // fallback for a genuinely promoted forbidden reference.
    compilation(&json!({
        "$schema": "http://json-schema.org/draft-04/schema#",
        "type": "object",
        "required": ["value"],
        "properties": {"value": {}},
        "contains": {"$ref": "https://annotation.invalid/draft4-data"}
    }));

    // A raw $ is an end-of-string assertion in a pattern. The escaped companion
    // matches the actual instance key, so both admission and validation matter.
    let modern = "https://json-schema.org/draft/2020-12/schema";
    let legacy = "http://json-schema.org/draft-07/schema#";
    for name in ["$ref", "$dynamicRef", "$recursiveRef"] {
        ok(
            &json!({
                "$schema": modern, "type": "object",
                "patternProperties": {
                    (name): false,
                    (format!(r"^\{name}$")): {"type": "integer"}
                },
                "additionalProperties": false
            }),
            &[json!({(name): 4})],
            &[json!({(name): "4"}), json!({"other": 4})],
        );
        for (draft, keyword) in [
            (modern, "dependentSchemas"),
            (legacy, "dependencies"),
            (modern, "dependencies"),
        ] {
            let mut s = json!({
                "$schema": draft, "type": "object",
                (keyword): {(name): {"required": ["price"], "properties": {"price": {"type": "integer"}}}}
            });
            ok(
                &s,
                &[json!({}), json!({(name): true, "price": 4})],
                &[json!({(name): true}), json!({(name): true, "price": "4"})],
            );
            s[keyword][name] = json!(false);
            ok(&s, &[json!({})], &[json!({(name): 4})]);
        }
        ok(
            &json!({"$schema": legacy, "dependencies": {(name): ["price"], "item": [name]}}),
            &[json!({}), json!({"item": 1, (name): 2, "price": 3})],
            &[json!({"item": 1}), json!({(name): 1})],
        );
        for (draft, keyword) in [
            (modern, "patternProperties"),
            (modern, "dependentSchemas"),
            (legacy, "dependencies"),
            (modern, "dependencies"),
            (modern, "$defs"),
            (legacy, "definitions"),
            (modern, "properties"),
        ] {
            let mut s = json!({"$schema": draft, (keyword): {(name): 17}});
            if !matches!(keyword, "properties" | "$defs" | "definitions") {
                compilation(&s);
            }
            for invalid in [json!("../external.json"), json!(false)] {
                s[keyword][name] = json!({(name): invalid});
                policy(&s);
            }
        }
    }

    // Deferred reference discovery and actual lookup have different roots in
    // the pinned library. Only lookup selects the policy target of #/default.
    let mut island = json!({
        "$schema": modern, "$id": "https://scope.invalid/root",
        "type": "object", "required": ["item"],
        "properties": {"item": {"$ref": "#/$defs/island"}},
        "default": {"type": "string"},
        "$defs": {"island": {
            "$id": "island/", "type": "object", "required": ["n"],
            "default": {"type": "integer"},
            "properties": {"n": {"$ref": "#/default"}}
        }}
    });
    let integer = json!({"item": {"n": 4}});
    let string = json!({"item": {"n": "4"}});
    ok(
        &island,
        std::slice::from_ref(&integer),
        std::slice::from_ref(&string),
    );
    island["default"] = json!({"type": "integer"});
    island["$defs"]["island"]["default"] = json!({"type": "string"});
    ok(&island, &[string], &[integer]);
    island["default"] = json!({"$ref": "https://annotation.invalid/root-only"});
    compilation(&island);
    island["default"] = json!({"type": "integer"});
    island["$defs"]["island"]["default"] =
        json!({"$ref": "https://annotation.invalid/island-only"});
    policy(&island);

    // A schema's own $vocabulary cannot disable its applicators. Only the
    // bundled meta-schema can do so. Keep an independent outer constraint.
    let meta = "https://scope.invalid/core-only";
    let core = json!({"https://json-schema.org/draft/2020-12/vocab/core": true});
    for referenced in [false, true] {
        let mut s = json!({
            "$schema": modern, "$id": "https://scope.invalid/vocab-root",
            "type": "object", "required": ["box", "guard"],
            "$defs": {"meta": {"$schema": modern, "$id": meta, "$vocabulary": core}},
            "properties": {"guard": {"type": "integer"}}
        });
        if referenced {
            s["properties"]["box"] = json!({"$ref": "#/$defs/child"});
        }
        let (location, key) = if referenced {
            ("$defs", "child")
        } else {
            ("properties", "box")
        };
        s[location][key] = json!({
            "$schema": modern, "$id": "child/", "$vocabulary": core,
            "properties": {"value": {"type": "integer"}}
        });
        let yes = json!({"box": {"value": 4}, "guard": 1});
        let bad_child = json!({"box": {"value": "4"}, "guard": 1});
        ok(
            &s,
            std::slice::from_ref(&yes),
            std::slice::from_ref(&bad_child),
        );
        s[location][key]["properties"]["value"]["$dynamicRef"] =
            json!("https://annotation.invalid/payload");
        policy(&s);
        s[location][key]["$schema"] = json!(meta);
        ok(
            &s,
            &[yes, bad_child],
            &[json!({"box": {}, "guard": "1"}), json!({"guard": 1})],
        );
        s[location][key]["$recursiveRef"] = json!("../external.json");
        policy(&s);
    }

    // A local dynamic pointer can promote data only in an active dialect.
    let mut edge = json!({
        "$schema": legacy, "type": "object", "required": ["n"],
        "properties": {"n": {"type": "integer", "$dynamicRef": "#/default"}},
        "default": {"$recursiveRef": false}
    });
    ok(&edge, &[json!({"n": 1})], &[json!({"n": "1"})]);
    edge["$schema"] = json!(modern);
    policy(&edge);
    edge["default"] = json!({"minimum": 1});
    ok(
        &edge,
        &[json!({"n": 1})],
        &[json!({"n": 0}), json!({"n": "1"})],
    );

    // Legacy $ref siblings and non-tuple additionalItems are not active paths.
    let mut sibling = json!({
        "$schema": legacy, "type": "object", "required": ["n"],
        "definitions": {"n": {"type": "integer"}},
        "properties": {"n": {"$ref": "#/definitions/n", "allOf": [{"$dynamicRef": "../external.json"}]}}
    });
    ok(&sibling, &[json!({"n": 1})], &[json!({"n": "1"})]);
    sibling["$schema"] = json!(modern);
    policy(&sibling);
    let mut tail = json!({
        "$schema": legacy, "type": "object", "required": ["list"],
        "properties": {"list": {"type": "array", "items": {"type": "integer"},
            "additionalItems": {"$dynamicRef": false}}}
    });
    ok(
        &tail,
        &[json!({"list": [1, 2]})],
        &[json!({"list": [1, "2"]})],
    );
    tail["properties"]["list"]["items"] = json!([{"type": "integer"}]);
    policy(&tail);
    tail["properties"]["list"]["additionalItems"] = json!({"type": "string"});
    ok(
        &tail,
        &[json!({"list": [1, "2"]})],
        &[json!({"list": ["1"]}), json!({"list": [1, 2]})],
    );

    // These modern content annotations hold schemas. Their constraints do not
    // validate the encoded string, but references inside them still obey policy.
    for draft in ["https://json-schema.org/draft/2019-09/schema", modern] {
        let mut s = json!({
            "$schema": draft, "type": "object", "required": ["encoded"],
            "properties": {"encoded": {"type": "string", "contentMediaType": "application/json",
                "contentSchema": {"type": "object", "properties": {"$ref": {"type": "integer"}}}}}
        });
        ok(
            &s,
            &[json!({"encoded": "false"})],
            &[json!({"encoded": false}), json!({})],
        );
        s["properties"]["encoded"]["contentSchema"] = json!(17);
        compilation(&s);
        s["properties"]["encoded"]["contentSchema"] = json!({"$dynamicRef": "../external.json"});
        policy(&s);
    }

    // A tuple reached through data has the same active item and tail positions.
    let mut promoted = json!({
        "$schema": legacy, "type": "object", "required": ["list"],
        "properties": {"list": {"$ref": "#/default"}},
        "default": tail["properties"]["list"]
    });
    ok(
        &promoted,
        &[json!({"list": [1, "2"]})],
        &[json!({"list": ["1"]}), json!({"list": [1, 2]})],
    );
    promoted["default"]["items"][0] = json!({"$recursiveRef": false});
    policy(&promoted);
    promoted["default"]["items"][0] = json!({"type": "integer"});
    promoted["default"]["additionalItems"] = json!({"$dynamicRef": "../external.json"});
    policy(&promoted);
    assert_eq!(failures.get(), 0, "schema context cases failed");
}

pub(crate) fn assert_instances(v: &jsonschema::Validator, yes: &[Value], no: &[Value]) {
    for instance in yes {
        assert!(v.is_valid(instance), "expected valid: {instance}");
    }
    for instance in no {
        assert!(!v.is_valid(instance), "expected invalid: {instance}");
    }
}
