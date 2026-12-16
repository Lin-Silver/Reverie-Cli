use super::*;
use crate::markets;
use serde_json::json;
use std::{fs, process::Command};
use tokio_util::sync::CancellationToken;

#[test]
fn http_manifest_archive_references_resolve_against_the_recorded_manifest_url() {
    let resolve = super::sources::market_archive_location;
    let base = "https://catalog.example.test/releases/marketplace.json?revision=one";
    for (reference, expected) in [
        (
            "./packages/plugin.zip",
            "https://catalog.example.test/releases/packages/plugin.zip",
        ),
        (
            "../plugin.zip?version=one",
            "https://catalog.example.test/plugin.zip?version=one",
        ),
        (
            "/downloads/plugin.zip",
            "https://catalog.example.test/downloads/plugin.zip",
        ),
        (
            "https://download.example.test/plugin.zip?version=one",
            "https://download.example.test/plugin.zip?version=one",
        ),
    ] {
        assert_eq!(
            resolve(reverie_protocol::MarketKind::Manifest, base, reference).unwrap(),
            expected
        );
    }
    for reference in [
        "file:///private/local.zip",
        r"C:\private\local.zip",
        "https://user:password@example.test/plugin.zip",
        "https://user@example.test/plugin.zip",
        "./packages/\nplugin.zip",
        "./packages/\rplugin.zip",
        "./packages/\0plugin.zip",
        "-plugin.zip",
        "",
    ] {
        assert!(
            resolve(reverie_protocol::MarketKind::Manifest, base, reference).is_err(),
            "{reference:?}"
        );
    }
}

#[test]
fn non_http_manifest_archive_locations_keep_the_existing_source_semantics() {
    let resolve = super::sources::market_archive_location;
    for kind in [
        reverie_protocol::MarketKind::Directory,
        reverie_protocol::MarketKind::Git,
    ] {
        for location in [
            "./offline.zip",
            r"C:\private\offline.zip",
            "https://download.example.test/plugin.zip",
        ] {
            assert_eq!(resolve(kind, "unused", location).unwrap(), location);
        }
    }
}

#[test]
fn git_subdir_accepts_github_shorthand_without_changing_git_urls() {
    let resolve = super::sources::market_git_location;
    assert_eq!(
        resolve("git-subdir", &json!({"url":"example/monorepo"})).unwrap(),
        "https://github.com/example/monorepo.git"
    );
    assert_eq!(
        resolve("git-subdir", &json!({"url":"example/monorepo.git"})).unwrap(),
        "https://github.com/example/monorepo.git"
    );
    assert_eq!(
        resolve("github", &json!({"repo":"example/monorepo"})).unwrap(),
        "https://github.com/example/monorepo.git"
    );
    for url in [
        "https://git.example.test/team/repo.git",
        "ssh://git@git.example.test/team/repo.git",
        "git@git.example.test:team/repo.git",
    ] {
        assert_eq!(resolve("git-subdir", &json!({"url":url})).unwrap(), url);
    }
    for repo in [
        "../escape",
        "example/..",
        "example/repo?token=secret",
        "example/repo/extra",
        "/repo",
        "example/",
    ] {
        assert!(resolve("github", &json!({"repo":repo})).is_err(), "{repo}");
    }
}

#[tokio::test]
async fn market_url_is_a_fixed_git_source_not_an_archive() {
    let root = tempfile::tempdir().unwrap();
    let repository = root.path().join("repository");
    let market = root.path().join("market");
    let app = root.path().join("app");
    fs::create_dir_all(repository.join("skills/sample")).unwrap();
    fs::create_dir_all(market.join(".claude-plugin")).unwrap();
    fs::write(
        repository.join("plugin.json"),
        r#"{"name":"url-fixture","license":"MIT"}"#,
    )
    .unwrap();
    fs::write(repository.join("LICENSE"), "MIT fixture.\n").unwrap();
    fs::write(
        repository.join("skills/sample/SKILL.md"),
        "---\nname: sample\ndescription: fixture\n---\nFIXED_GIT_BODY\n",
    )
    .unwrap();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .args(args)
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--initial-branch=main"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Reverie fixture",
        "-c",
        "user.email=fixture@localhost",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "fixture",
    ]);
    let commit = git(&["rev-parse", "HEAD"]);
    fs::write(market.join(".claude-plugin/marketplace.json"),serde_json::to_vec(&json!({"name":"url-market","plugins":[{"name":"url-fixture","source":{"source":"url","url":repository,"sha":commit}}]})).unwrap()).unwrap();
    let source = markets::add(
        &app,
        serde_json::from_value(json!({"name":"URL market","kind":"directory","location":market}))
            .unwrap(),
    )
    .unwrap();
    let cancelled = CancellationToken::new();
    let catalog = markets::refresh(
        &app,
        serde_json::from_value(json!({"market_id":source["source"]["id"]})).unwrap(),
        &cancelled,
    )
    .await
    .unwrap();
    let store = PluginStore::new(&app).unwrap();
    let candidate = store
        .prepare(
            &app,
            serde_json::from_value(
                json!({"source":{"kind":"market","entry_id":catalog["items"][0]["id"]}}),
            )
            .unwrap(),
            &cancelled,
        )
        .await
        .unwrap();
    assert_eq!(candidate["candidate"]["verification"], "fixed_git");
    assert_eq!(
        candidate["candidate"]["source"]["resolved"]["commit"],
        commit
    );
    assert!(
        candidate["candidate"]["components"]
            .as_array()
            .unwrap()
            .iter()
            .any(|component| component["kind"] == "skill")
    );
    assert!(
        !candidate["candidate"]["approval_required"]
            .as_bool()
            .unwrap()
    );
}
