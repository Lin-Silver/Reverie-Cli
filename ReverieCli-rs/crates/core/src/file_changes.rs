//! Bounded, read-only projection of tracked edits for the desktop inspector.

use crate::{
    Kernel, Result,
    recovery::{FileOperation, FileSnapshot, RecoveryOwner, RecoveryStore},
};
use serde_json::{Value, json};
use std::path::Path;

impl Kernel {
    pub(super) fn handle_file_changes(&self, payload: &Value) -> Result<(&'static str, Value)> {
        let id = crate::string(payload, "sessionId")?;
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err("File changes require a valid session ID.".into());
        }
        let assistant = match payload.get("assistantId") {
            None | Some(Value::Null) => false,
            Some(value) if value == "aio" => true,
            _ => return Err("Unknown assistant scope.".into()),
        };
        let root = match payload.get("projectRoot") {
            None | Some(Value::Null) => self.project_root.canonicalize()?,
            Some(Value::String(value)) if !value.is_empty() => Path::new(value).canonicalize()?,
            _ => return Err("Invalid file changes project root.".into()),
        };
        let base = if assistant {
            crate::modes::aio::data_directory(&self.app_root)
        } else if root == self.project_root.canonicalize()? {
            self.project_data_dir.clone()
        } else {
            crate::project_storage::find_existing(&self.app_root.join(".reverie/projects"), &root)?
                .ok_or("File changes conversation does not exist in this scope.")?
        };
        let base = base.canonicalize()?;
        let database = base.join("conversations.sqlite3");
        if database.canonicalize()? != database || !database.is_file() {
            return Err("File changes require the original conversation database.".into());
        }
        let db = rusqlite::Connection::open_with_flags(
            &database,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let metadata: String = db
            .query_row(
                "SELECT metadata FROM conversations WHERE id=?1 AND deleted=0",
                [id],
                |row| row.get(0),
            )
            .map_err(|error| {
                if matches!(error, rusqlite::Error::QueryReturnedNoRows) {
                    "File changes conversation does not exist in this scope.".to_string()
                } else {
                    "Cannot inspect the existing conversation store.".to_string()
                }
            })?;
        if assistant {
            let metadata: Value = serde_json::from_str(&metadata)?;
            if let Some(workspace) = metadata["workspace_path"]
                .as_str()
                .filter(|path| !path.is_empty())
                && Path::new(workspace).canonicalize()? != root
            {
                return Err("File changes conversation does not exist in this scope.".into());
            }
        }
        match self.app_root.join(".reverie/recovery").symlink_metadata() {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // An absent ledger cannot confirm coverage; keep the legacy envelope.
                return Ok(("file.changes", json!({"session_id":id,"changes":[]})));
            }
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        let owner = RecoveryOwner::new(&database, id)?;
        let store = RecoveryStore::open_read_only(&self.app_root)?;
        let mut changes = Vec::new();
        let mut budget = 240_000;
        let partial = store.visit_applied_file_changes(&owner, |first, last| {
            if let Some(change) = project(first, last, &root, &mut budget) {
                changes.push(change);
            }
        })?;
        changes.reverse();
        Ok((
            "file.changes",
            json!({"session_id":id,"changes":changes,"partial":partial}),
        ))
    }
}

fn private_path(path: &Path) -> bool {
    path.iter().any(|component| {
        let text = component.to_string_lossy().to_ascii_lowercase();
        text == ".env"
            || text.starts_with(".env.")
            || text == ".ssh"
            || [".key", ".pem", ".pfx", ".p12"]
                .iter()
                .any(|ext| text.ends_with(ext))
    })
}

fn snapshot_text(snapshot: &FileSnapshot) -> Option<&str> {
    let bytes = snapshot.bytes.as_deref().unwrap_or_default();
    if bytes.len() > 256 * 1024 || bytes.contains(&0) {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    (!text.contains("PRIVATE KEY-----")).then_some(text)
}

fn project(
    first: &FileOperation,
    last: &FileOperation,
    project_root: &Path,
    budget: &mut usize,
) -> Option<Value> {
    let after = last.after.as_ref()?;
    if first.before.bytes == after.bytes {
        return None;
    }
    let before = &first.before;
    let operation = match (before.bytes.is_some(), after.bytes.is_some()) {
        (false, true) => "create",
        (true, false) => "delete",
        _ => "modify",
    };
    let relative = &last.relative_path;
    let label = if last.execution_root == project_root {
        relative.clone()
    } else {
        last.execution_root.join(relative)
    };
    let label = label.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let label = if let Some(network) = label.strip_prefix("//?/UNC/") {
        format!("//{network}")
    } else {
        label
            .strip_prefix("//?/")
            .map(str::to_owned)
            .unwrap_or(label)
    };
    let safe_label = label.replace(['\n', '\r'], " ");
    let preview = if private_path(relative) {
        None
    } else {
        snapshot_text(before)
            .zip(snapshot_text(after))
            .map(|(before, after)| diff(&safe_label, before, after, (*budget).min(60_000)))
    };
    let unavailable = preview.as_ref().is_none_or(|p| p.diff.is_empty());
    let preview = preview.unwrap_or_default();
    *budget = budget.saturating_sub(preview.diff.len());
    Some(json!({
        "path": label, "operation": operation, "timestamp":last.created_at,
        "diff":preview.diff,"additions":preview.additions,"deletions":preview.deletions,
        "unavailable":unavailable,"truncated":preview.truncated
    }))
}

#[derive(Default)]
struct Preview {
    diff: String,
    additions: usize,
    deletions: usize,
    truncated: bool,
}

const LCS_BUDGET: usize = 250_000;
const PREVIEW_LINES: usize = 2_000;

fn matrix_size(old: &[&str], new: &[&str]) -> usize {
    (old.len() + 1).saturating_mul(new.len() + 1)
}

fn trim_common(old: &[&str], new: &[&str]) -> (usize, usize, usize) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (head, old.len() - tail, new.len() - tail)
}

fn unique_lines<'a>(lines: &[&'a str]) -> std::collections::HashMap<&'a str, Option<usize>> {
    let mut positions = std::collections::HashMap::new();
    for (index, &line) in lines.iter().enumerate() {
        positions
            .entry(line)
            .and_modify(|value| *value = None)
            .or_insert(Some(index));
    }
    positions
}

// Match unchanged unique lines in monotonically increasing order. The
// longest ordered anchor chain prevents a moved line from displacing the
// matching suffix. Use the expensive LCS only inside the intervening gaps.
fn sparse_anchors(old: &[&str], new: &[&str]) -> Vec<(usize, usize)> {
    let previous = unique_lines(old);
    let current = unique_lines(new);
    let mut tails: Vec<usize> = Vec::new();
    let mut matches: Vec<(usize, usize, Option<usize>)> = Vec::new();
    for (x, &line) in old.iter().enumerate() {
        if previous.get(line) != Some(&Some(x)) {
            continue;
        }
        let Some(Some(y)) = current.get(line).copied() else {
            continue;
        };
        let slot = tails.partition_point(|index| matches[*index].1 < y);
        let predecessor = slot.checked_sub(1).map(|index| tails[index]);
        let index = matches.len();
        matches.push((x, y, predecessor));
        if slot == tails.len() {
            tails.push(index);
        } else {
            tails[slot] = index;
        }
    }
    let mut anchors = Vec::with_capacity(tails.len());
    let mut next = tails.last().copied();
    while let Some(index) = next {
        let (x, y, predecessor) = matches[index];
        anchors.push((x, y));
        next = predecessor;
    }
    anchors.reverse();
    // Repeated lines may provide no unique anchors (for example a generated
    // configuration table). Aligned exact matches still yield valid hunks.
    if anchors.is_empty() && old.len() == new.len() {
        anchors.extend(
            old.iter()
                .zip(new)
                .enumerate()
                .filter_map(|(i, (a, b))| (a == b).then_some((i, i))),
        );
    }
    anchors
}

struct Hunk<'a> {
    old_start: usize,
    new_start: usize,
    old: &'a [&'a str],
    new: &'a [&'a str],
}

impl Hunk<'_> {
    fn header(&self, old_count: usize, new_count: usize) -> String {
        format!(
            "@@ -{},{} +{},{} @@\n",
            self.old_start + usize::from(old_count != 0),
            old_count,
            self.new_start + usize::from(new_count != 0),
            new_count
        )
    }

    fn append(&self, out: &mut Preview, budget: &mut PreviewBudget) {
        let (a, b) = (self.old, self.new);
        let cells = matrix_size(a, b);
        let header = self.header(a.len(), b.len());
        let header_size = out.diff.len() + header.len();
        if cells > budget.cells || header_size >= budget.bytes || budget.lines >= PREVIEW_LINES {
            out.truncated = true;
            return;
        }
        budget.cells -= cells;
        budget.lines += 1;
        let width = b.len() + 1;
        let mut lengths = vec![0_u32; cells];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                let k = i * width + j;
                lengths[k] = if a[i] == b[j] {
                    1 + lengths[k + width + 1]
                } else {
                    lengths[k + width].max(lengths[k + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        let mut body = String::new();
        while i < a.len() || j < b.len() {
            let (mark, line) = if i < a.len() && j < b.len() && a[i] == b[j] {
                (' ', a[i])
            } else if i < a.len()
                && (j == b.len() || lengths[(i + 1) * width + j] >= lengths[i * width + j + 1])
            {
                ('-', a[i])
            } else {
                ('+', b[j])
            };
            let no_newline = !line.ends_with(['\r', '\n']);
            let note = if no_newline {
                "\\ No newline at end of file\n"
            } else {
                ""
            };
            let content = line.trim_end_matches(['\r', '\n']);
            let more_lines = 1 + usize::from(no_newline);
            if budget.lines + more_lines > PREVIEW_LINES
                || header_size + body.len() + content.len() + note.len() + 2 > budget.bytes
            {
                out.truncated = true;
                break;
            }
            budget.lines += more_lines;
            body.push(mark);
            body.push_str(content);
            body.push('\n');
            body.push_str(note);
            i += usize::from(mark != '+');
            j += usize::from(mark != '-');
            out.additions += usize::from(mark == '+');
            out.deletions += usize::from(mark == '-');
        }
        if !body.is_empty() || !out.truncated {
            // The header always describes the shown lines, even when a
            // byte/line limit ends the preview before the rest of the hunk.
            out.diff.push_str(&self.header(i, j));
            out.diff.push_str(&body);
        }
    }
}

struct PreviewBudget {
    cells: usize,
    bytes: usize,
    lines: usize,
}

/// Retain the exact terminator for comparisons and hunk ranges. A CRLF
/// pair is one line ending; legacy bare CR is also a line ending.
fn preview_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    if !bytes.contains(&b'\r') {
        return text.split_inclusive('\n').collect();
    }
    let mut lines = Vec::new();
    let mut start = 0;
    let mut end = 0;
    while end < bytes.len() {
        let byte = bytes[end];
        end += 1;
        if byte == b'\r' && bytes.get(end) == Some(&b'\n') {
            end += 1;
        }
        if matches!(byte, b'\r' | b'\n') {
            lines.push(&text[start..end]);
            start = end;
        }
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn diff(path: &str, old: &str, new: &str, limit: usize) -> Preview {
    let old = preview_lines(old);
    let new = preview_lines(new);
    let (prefix, old_end, new_end) = trim_common(&old, &new);
    let (old, new) = (&old[prefix..old_end], &new[prefix..new_end]);
    let mut out = Preview {
        diff: format!("--- a/{path}\n+++ b/{path}\n"),
        ..Preview::default()
    };
    let mut budget = PreviewBudget {
        cells: LCS_BUDGET,
        bytes: limit,
        lines: 2,
    };
    if matrix_size(old, new) <= LCS_BUDGET {
        Hunk {
            old_start: prefix,
            new_start: prefix,
            old,
            new,
        }
        .append(&mut out, &mut budget);
    } else {
        let mut from = (0, 0);
        for (x, y) in sparse_anchors(old, new)
            .into_iter()
            .chain(std::iter::once((old.len(), new.len())))
        {
            let a = &old[from.0..x];
            let b = &new[from.1..y];
            let (shared, old_end, new_end) = trim_common(a, b);
            if old_end != shared || new_end != shared {
                Hunk {
                    old_start: prefix + from.0 + shared,
                    new_start: prefix + from.1 + shared,
                    old: &a[shared..old_end],
                    new: &b[shared..new_end],
                }
                .append(&mut out, &mut budget);
                if out.truncated {
                    break;
                }
            }
            from = (x + 1, y + 1);
        }
    }
    if out.additions + out.deletions == 0 && out.truncated {
        out.diff.clear();
    }
    Preview {
        diff: out.diff.trim_end_matches('\n').to_owned(),
        ..out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_recognizes_bare_cr_and_mixed_line_endings() {
        assert_eq!(
            preview_lines("甲\r\n乙\r\r丙\n丁"),
            ["甲\r\n", "乙\r", "\r", "丙\n", "丁"]
        );
        for (old, new) in [
            ("first\r旧\rfinal\r", "first\r新\rfinal\r"),
            ("first\r\n旧\rfinal\n", "first\r\n新\rfinal\n"),
        ] {
            let out = diff("legacy-cr.txt", old, new, 60_000);
            assert_eq!((out.additions, out.deletions), (1, 1));
            assert!(!out.truncated);
            assert!(out.diff.ends_with("@@ -2,1 +2,1 @@\n-旧\n+新"));
            assert!(!out.diff.contains('\r'));
            assert!(!out.diff.contains("No newline"));
        }
        let terminated = diff("final.txt", "prefix\r尾", "prefix\r尾\r", 60_000);
        assert_eq!((terminated.additions, terminated.deletions), (1, 1));
        assert!(
            terminated
                .diff
                .ends_with("@@ -2,1 +2,1 @@\n-尾\n\\ No newline at end of file\n+尾")
        );
    }

    #[test]
    fn sparse_replacements_keep_hunks_and_shifted_line_numbers() {
        let mut before = (1..=900)
            .map(|line| format!("line {line}\r\n"))
            .collect::<Vec<_>>();
        let mut after = before.clone();
        after.splice(700..701, ["新版本\r\n".to_owned()]);
        after.splice(100..101, ["第一处\r\n".to_owned(), "插入\r\n".to_owned()]);
        let out = diff("fixture.txt", &before.concat(), &after.concat(), 60_000);
        assert!(!out.truncated);
        assert_eq!((out.additions, out.deletions), (3, 2));
        assert!(
            out.diff
                .contains("@@ -101,1 +101,2 @@\n-line 101\n+第一处\n+插入\n")
        );
        assert!(
            out.diff
                .ends_with("@@ -701,1 +702,1 @@\n-line 701\n+新版本")
        );
        assert!(!out.diff.contains("line 400"));

        before.fill("repeated\n".into());
        let mut after = before.clone();
        after[100] = "new first\n".into();
        after[700] = "new second\n".into();
        let out = diff("repeat.txt", &before.concat(), &after.concat(), 60_000);
        assert_eq!((out.additions, out.deletions), (2, 2));
        assert!(!out.truncated);
        assert!(out.diff.contains("@@ -701,1 +701,1 @@"));
    }

    #[test]
    fn preview_limits_apply_across_hunks_and_preserve_shown_coordinates() {
        let middle = (0..950)
            .map(|i| format!("unmodified {i}\n"))
            .collect::<String>();
        let old = format!("before\n{middle}{}", "unmatched old\n".repeat(750));
        let new = format!("after\n{middle}{}", "unmatched new\n".repeat(750));
        let out = diff("limit.txt", &old, &new, 60_000);
        assert_eq!((out.additions, out.deletions), (1, 1));
        assert!(out.truncated);
        assert!(out.diff.ends_with("@@ -1,1 +1,1 @@\n-before\n+after"));
        let bounded = diff("cap.txt", "", &"新\n".repeat(50), 51);
        assert!(bounded.truncated);
        assert!(bounded.diff.len() <= 51);
        assert!(
            bounded
                .diff
                .contains(&format!("@@ -0,0 +1,{} @@", bounded.additions))
        );
        assert!(bounded.additions > 0);
        let insertion = diff("insert.txt", "one\nlast\n", "one\nadded\nlast\n", 60_000);
        assert!(insertion.diff.ends_with("@@ -1,0 +2,1 @@\n+added"));
        let deletion = diff("delete.txt", "one\nold\nlast\n", "one\nlast\n", 60_000);
        assert!(deletion.diff.ends_with("@@ -2,1 +1,0 @@\n-old"));
    }

    #[test]
    fn exact_counts_preserve_internal_unchanged_lines_and_unicode() {
        let out = diff(
            "notes.txt",
            "before\r\nshared\r\nold",
            "new\r\nshared\r\n++\u{65b0}",
            60_000,
        );
        assert_eq!((out.additions, out.deletions), (2, 2));
        assert!(out.diff.contains("\n shared\n"));
        assert!(
            out.diff
                .contains("\n+++\u{65b0}\n\\ No newline at end of file")
        );
        assert!(!out.truncated);
    }

    #[test]
    fn preview_is_bounded_and_does_not_split_multibyte_lines() {
        let out = diff("notes.txt", "", "\u{661f}\n".repeat(2100).as_str(), 60_000);
        assert!(out.truncated);
        assert_eq!(out.additions, 1997);
        let out = diff("notes.txt", "", &"\u{661f}".repeat(400), 80);
        assert!(out.truncated && out.diff.is_empty());
        assert!(private_path(Path::new("project/.env.local")));
        assert!(private_path(Path::new("certificates/a.pem")));
        assert!(!private_path(Path::new("story/chapter.txt")));
    }

    fn sdk_changes(
        kernel: &mut Kernel,
        session: &str,
        project: Option<&Path>,
    ) -> reverie_protocol::Reply {
        kernel.dispatch(reverie_protocol::Request {
            id: json!("fixture-file-changes"),
            action: "getFileChanges".into(),
            payload: json!({"sessionId":session,"projectRoot":project}),
        })
    }

    fn fixture_kernel() -> (tempfile::TempDir, tempfile::TempDir, Kernel, String) {
        let project = tempfile::tempdir().unwrap();
        let app = tempfile::tempdir().unwrap();
        let mut kernel = Kernel::with_app_root(project.path().into(), app.path().into()).unwrap();
        let session = kernel
            .session_store()
            .unwrap()
            .create(Some("synthetic"), Default::default())
            .unwrap()
            .id;
        (project, app, kernel, session)
    }

    #[test]
    fn sdk_file_change_coverage_distinguishes_absent_valid_and_unreadable_ledger() {
        let (_project, app, mut kernel, session) = fixture_kernel();
        let absent = sdk_changes(&mut kernel, &session, None);
        assert_eq!(absent.kind, "file.changes");
        assert_eq!(absent.fields["changes"], json!([]));
        assert!(!absent.fields.contains_key("partial"));
        let directory = app.path().join(".reverie/recovery");
        assert!(!directory.exists());

        let store = RecoveryStore::open(app.path()).unwrap();
        let empty = sdk_changes(&mut kernel, &session, None);
        assert_eq!(empty.kind, "file.changes");
        assert_eq!(empty.fields["changes"], json!([]));
        assert_eq!(empty.fields["partial"], false);
        assert_eq!(
            sdk_changes(&mut kernel, "foreign-session", None).kind,
            "error"
        );

        drop(store);
        let db = directory.join("recovery.sqlite3");
        let version = rusqlite::Connection::open(&db).unwrap();
        version.pragma_update(None, "user_version", 998).unwrap();
        drop(version);
        let unrecognized = sdk_changes(&mut kernel, &session, None);
        assert_eq!(unrecognized.kind, "error");
        assert!(!unrecognized.fields.contains_key("partial"));
        assert!(
            unrecognized.fields["error"]
                .as_str()
                .unwrap()
                .contains("Unsupported private recovery ledger version")
        );
        std::fs::remove_file(&db).unwrap();
        let missing_db = sdk_changes(&mut kernel, &session, None);
        assert_eq!(missing_db.kind, "error");
        assert!(!missing_db.fields.contains_key("partial"));
        assert!(!db.exists());
    }

    #[test]
    fn sdk_file_change_coverage_counts_distinct_candidates_before_net_filtering() {
        use crate::recovery::{FilePermissions, MutationPreparation, OperationIdentity, capture};
        let (project, app, mut kernel, session) = fixture_kernel();
        let db = kernel.session_store().unwrap().database_path.clone();
        let owner = RecoveryOwner::new(&db, &session).unwrap();
        let foreign_id = kernel
            .session_store()
            .unwrap()
            .create(Some("foreign fixture"), Default::default())
            .unwrap()
            .id;
        let foreign = RecoveryOwner::new(&db, &foreign_id).unwrap();
        let store = RecoveryStore::open(app.path()).unwrap();
        let lease = store.shared_lease(project.path()).unwrap();
        let probe_file = project.path().join(".mode-probe");
        std::fs::write(&probe_file, "permissions fixture").unwrap();
        let permissions =
            FilePermissions::from_native(&std::fs::metadata(probe_file).unwrap().permissions());
        let mut call = 0;
        let mut write = |owner: &RecoveryOwner, path: &Path, content: &str| {
            call += 1;
            let prior = capture(&lease, path).unwrap();
            let intended_permissions = prior
                .permissions
                .clone()
                .unwrap_or_else(|| permissions.clone());
            let after = FileSnapshot::present(content.as_bytes().to_vec(), intended_permissions);
            let guard = store
                .begin_mutation(
                    &lease,
                    OperationIdentity::new(
                        owner.clone(),
                        "synthetic-run",
                        &format!("call-{call}"),
                        &json!(path),
                    ),
                    path,
                    prior,
                    after,
                )
                .unwrap();
            let MutationPreparation::Prepared(guard) = guard else {
                panic!("unique fixture mutation must be prepared");
            };
            std::fs::write(project.path().join(path), content).unwrap();
            assert_eq!(
                guard
                    .complete(capture(&lease, path).unwrap())
                    .unwrap()
                    .state,
                "applied"
            );
        };

        write(&owner, Path::new("older.txt"), "older effective change\n");
        for index in 0..99 {
            let name = format!("reverted-{index}.txt");
            let path = Path::new(&name);
            std::fs::write(project.path().join(path), "unchanged\n").unwrap();
            write(&owner, path, "temporary\n");
            write(&owner, path, "unchanged\n");
        }
        write(
            &foreign,
            Path::new("foreign.txt"),
            "must not appear in the original session\n",
        );
        // Exercise the same physical root/path under another session owner.
        write(
            &foreign,
            Path::new("older.txt"),
            "different owner's newer change\n",
        );

        let exact = sdk_changes(&mut kernel, &session, None);
        assert_eq!(exact.kind, "file.changes");
        assert_eq!(exact.fields["partial"], false);
        let changes = exact.fields["changes"].as_array().unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0]["path"], "older.txt");
        assert!(
            changes[0]["diff"]
                .as_str()
                .unwrap()
                .contains("older effective change")
        );
        assert!(
            !changes[0]["diff"]
                .as_str()
                .unwrap()
                .contains("different owner")
        );

        let path = Path::new("reverted-99.txt");
        std::fs::write(project.path().join(path), "unchanged\n").unwrap();
        write(&owner, path, "temporary\n");
        write(&owner, path, "unchanged\n");
        let capped = sdk_changes(&mut kernel, &session, None);
        assert_eq!(capped.kind, "file.changes");
        assert_eq!(capped.fields["changes"], json!([]));
        assert_eq!(capped.fields["partial"], true);
        let other = sdk_changes(&mut kernel, &foreign_id, None);
        assert_eq!(other.kind, "file.changes");
        assert_eq!(other.fields["partial"], false);
        assert_eq!(other.fields["changes"].as_array().unwrap().len(), 2);
        let unrelated_project = tempfile::tempdir().unwrap();
        assert_eq!(
            sdk_changes(&mut kernel, &session, Some(unrelated_project.path())).kind,
            "error"
        );
    }
}
