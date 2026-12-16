use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Map;
use std::fs;

fn seed(directory: &Path, assistant: bool) -> (SessionStore, PathBuf, Value) {
    let root = directory.join(if assistant { "aio" } else { "data" });
    fs::create_dir_all(root.join("computer-use")).unwrap();
    let mut store = if assistant {
        SessionStore::open_assistant(&root)
    } else {
        SessionStore::open(&root, directory)
    }
    .unwrap();
    let page = store.create(None, Map::new()).unwrap();
    store
        .begin_run(
            &page.id,
            "preview-run",
            &json!({"settings":{}}),
            page.revision,
            &json!({"executionRoot":directory,"prompt":"capture"}),
            &json!({"role":"user","content":"capture"}),
        )
        .unwrap();
    let filename = "img-0123456789abcdef0123456789abcdef.png";
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut png, ImageFormat::Png)
        .unwrap();
    let bytes = png.into_inner();
    fs::write(root.join("computer-use").join(filename), &bytes).unwrap();
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let receipt = json!({"schema":"reverie.computer-image.v1","image_id":filename.trim_end_matches(".png"),"filename":filename,
        "sha256":digest,"byte_length":bytes.len(),"project_root":directory,"execution_root":directory,
        "session_id":page.id,"run_id":"preview-run","assistant_id":if assistant { json!("aio") } else { Value::Null }});
    save_computer_image_receipt(&root, filename, &receipt).unwrap();
    (store, root, receipt)
}

fn payload(root: &Path, receipt: &Value) -> Value {
    json!({"file":root.join("computer-use").join(receipt["filename"].as_str().unwrap())})
}

fn write_receipt(root: &Path, receipt: &Value) {
    fs::write(
        root.join("computer-use").join(format!(
            "{}.receipt.json",
            receipt["image_id"].as_str().unwrap()
        )),
        serde_json::to_vec(receipt).unwrap(),
    )
    .unwrap();
}

#[test]
fn preview_accepts_a_real_started_run_receipt_and_survives_restart() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    let mut request = payload(&root, &receipt);
    let result = resolve(&root, directory.path(), false, &request, &store).unwrap();
    assert_eq!(result["sha256"], receipt["sha256"]);
    assert_eq!(result["session_id"], receipt["session_id"]);
    request["sessionId"] = receipt["session_id"].clone();
    request["runId"] = receipt["run_id"].clone();
    request["assistantId"] = Value::Null;
    assert!(resolve(&root, directory.path(), false, &request, &store).is_ok());
    drop(store);
    let store = SessionStore::open(&root, directory.path()).unwrap();
    assert!(resolve(&root, directory.path(), false, &request, &store).is_ok());
    for key in ["sessionId", "runId", "assistantId"] {
        let mut wrong = request.clone();
        wrong[key] = json!("different");
        assert!(
            resolve(&root, directory.path(), false, &wrong, &store).is_err(),
            "{key}"
        );
    }
    let receipt_path = root.join("computer-use").join(format!(
        "{}.receipt.json",
        receipt["image_id"].as_str().unwrap()
    ));
    let original = fs::read(&receipt_path).unwrap();
    assert!(
        save_computer_image_receipt(&root, receipt["filename"].as_str().unwrap(), &receipt)
            .is_err()
    );
    assert_eq!(fs::read(receipt_path).unwrap(), original);
}

#[test]
fn preview_returns_the_verified_snapshot_even_if_the_original_path_changes() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    let request = payload(&root, &receipt);
    let path = Path::new(request["file"].as_str().unwrap());
    let original = fs::read(path).unwrap();
    let response = resolve(&root, directory.path(), false, &request, &store).unwrap();
    assert_eq!(response["mime_type"], "image/png");
    let snapshot = STANDARD
        .decode(response["image_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(snapshot, original);
    fs::write(path, b"replaced after kernel validation").unwrap();
    assert_eq!(
        STANDARD
            .decode(response["image_base64"].as_str().unwrap())
            .unwrap(),
        original
    );
    assert_ne!(fs::read(path).unwrap(), snapshot);
    assert!(resolve(&root, directory.path(), false, &request, &store).is_err());
}

#[test]
fn preview_rejects_foreign_owner_aio_prefix_paths_and_unverifiable_legacy_images() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    let request = payload(&root, &receipt);
    let (aio, aio_root, aio_receipt) = seed(directory.path(), true);
    let mut aio_request = payload(&aio_root, &aio_receipt);
    aio_request["assistantId"] = json!("aio");
    assert!(resolve(&aio_root, directory.path(), true, &aio_request, &aio).is_ok());
    assert!(resolve(&root, directory.path(), false, &aio_request, &store).is_err());
    assert!(resolve(&aio_root, directory.path(), true, &request, &aio).is_err());
    assert!(
        resolve(
            &root,
            &directory.path().join("foreign"),
            false,
            &request,
            &store
        )
        .is_err()
    );
    for requested in [
        root.join("computer-use-foreign")
            .join(receipt["filename"].as_str().unwrap()),
        root.join("computer-use")
            .join("..")
            .join("computer-use")
            .join(receipt["filename"].as_str().unwrap()),
        PathBuf::from(receipt["filename"].as_str().unwrap()),
    ] {
        assert!(
            resolve(
                &root,
                directory.path(),
                false,
                &json!({"file":requested}),
                &store
            )
            .is_err()
        );
    }
    let receipt_path = root.join("computer-use").join(format!(
        "{}.receipt.json",
        receipt["image_id"].as_str().unwrap()
    ));
    fs::remove_file(receipt_path).unwrap();
    let error = resolve(&root, directory.path(), false, &request, &store)
        .unwrap_err()
        .to_string();
    assert!(error.contains("unverifiable provenance"), "{error}");
}

#[test]
fn preview_rejects_tampered_receipts_files_and_nonstarted_or_foreign_runs() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    let request = payload(&root, &receipt);
    for (key, value) in [
        ("schema", json!("other")),
        ("image_id", json!("img-ffffffffffffffffffffffffffffffff")),
        ("filename", json!("other.png")),
        ("sha256", json!("bad")),
        ("byte_length", json!(0)),
        ("project_root", json!(directory.path().join("other"))),
        ("execution_root", json!(directory.path().join("other"))),
        ("session_id", json!("different")),
        ("run_id", json!("different")),
        ("assistant_id", json!("aio")),
    ] {
        let mut wrong = receipt.clone();
        wrong[key] = value;
        write_receipt(&root, &wrong);
        // A changed image_id writes a different receipt, so replace the original too.
        fs::write(
            root.join("computer-use").join(format!(
                "{}.receipt.json",
                receipt["image_id"].as_str().unwrap()
            )),
            serde_json::to_vec(&wrong).unwrap(),
        )
        .unwrap();
        assert!(
            resolve(&root, directory.path(), false, &request, &store).is_err(),
            "{key}"
        );
    }
    write_receipt(&root, &receipt);
    store
        .db
        .execute("UPDATE task_runs SET request='{}'", [])
        .unwrap();
    assert!(resolve(&root, directory.path(), false, &request, &store).is_err());
    store
        .db
        .execute(
            "UPDATE task_runs SET request=?",
            [json!({"_native_started":true,"executionRoot":directory.path()}).to_string()],
        )
        .unwrap();
    let path = root
        .join("computer-use")
        .join(receipt["filename"].as_str().unwrap());
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, b"changed").unwrap();
    assert!(resolve(&root, directory.path(), false, &request, &store).is_err());
    fs::write(path, bytes).unwrap();
    store
        .db
        .execute(
            "UPDATE conversations SET metadata=?",
            [json!({"assistant_id":"aio"}).to_string()],
        )
        .unwrap();
    assert!(resolve(&root, directory.path(), false, &request, &store).is_err());
}

#[test]
fn preview_requires_decodable_png_and_enforces_twenty_mib_limit() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, mut receipt) = seed(directory.path(), false);
    let request = payload(&root, &receipt);
    let path = root
        .join("computer-use")
        .join(receipt["filename"].as_str().unwrap());
    for bytes in [b"not a png".to_vec(), b"\x89PNG\r\n\x1a\ncorrupt".to_vec()] {
        fs::write(&path, &bytes).unwrap();
        receipt["sha256"] = json!(
            Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        receipt["byte_length"] = json!(bytes.len());
        write_receipt(&root, &receipt);
        assert!(resolve(&root, directory.path(), false, &request, &store).is_err());
    }
    fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_len(IMAGE_LIMIT + 1)
        .unwrap();
    let error = resolve(&root, directory.path(), false, &request, &store)
        .unwrap_err()
        .to_string();
    assert!(error.contains("size limit"), "{error}");
}

#[test]
fn preview_rejects_queued_runs_even_with_an_inconsistent_started_marker() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    store
        .db
        .execute("UPDATE task_runs SET state='queued'", [])
        .unwrap();
    assert!(
        resolve(
            &root,
            directory.path(),
            false,
            &payload(&root, &receipt),
            &store
        )
        .is_err()
    );
}

#[cfg(windows)]
fn link_directory(original: &Path, link: &Path) {
    // A junction exercises the same no-follow boundary without requiring the
    // optional Windows symbolic-link privilege.
    let result = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(original)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "junction fixture: {}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(unix)]
fn link_directory(original: &Path, link: &Path) {
    std::os::unix::fs::symlink(original, link).unwrap();
}

fn remove_directory_link(link: &Path) {
    #[cfg(windows)]
    fs::remove_dir(link).unwrap();
    #[cfg(unix)]
    fs::remove_file(link).unwrap();
}

#[test]
fn preview_and_writer_reject_directory_links_at_the_root_and_photo_directory() {
    let directory = tempfile::tempdir().unwrap();
    let (store, root, receipt) = seed(directory.path(), false);
    let linked = directory.path().join("linked-data");
    link_directory(&root, &linked);
    assert!(
        resolve(
            &linked,
            directory.path(),
            false,
            &payload(&linked, &receipt),
            &store
        )
        .is_err()
    );
    assert!(
        save_computer_image_receipt(&linked, receipt["filename"].as_str().unwrap(), &receipt)
            .is_err()
    );
    let other = directory.path().join("other-data");
    fs::create_dir(&other).unwrap();
    link_directory(&root.join("computer-use"), &other.join("computer-use"));
    assert!(
        resolve(
            &other,
            directory.path(),
            false,
            &payload(&other, &receipt),
            &store
        )
        .is_err()
    );
    assert!(
        save_computer_image_receipt(&other, receipt["filename"].as_str().unwrap(), &receipt)
            .is_err()
    );
    remove_directory_link(&linked);
    remove_directory_link(&other.join("computer-use"));
}
