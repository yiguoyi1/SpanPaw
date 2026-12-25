//! Exercise the real Windows staging handles. No fault-injection flags exist in the binary.
use super::*;
use crate::contract::Op;
use crate::transfer::edit;
use serde_json::json;
use std::fs;
use std::path::Path;

fn inputs(dir: &Path, n: usize) {
    for i in 0..n {
        fs::write(dir.join(format!("{i}.cfg")), b"zone=before\n").unwrap();
    }
}

fn review(scope: &Scope, n: usize) -> (Group, Vec<Request>) {
    let mut group = Group::new(true);
    let requests = (0..n)
        .map(|i| {
            let args =
                json!({"resource":format!("{i}.cfg"),"old":"before","new":"after","dry_run":true});
            let mut req =
                Request::parse(Op::Edit, args.as_object().unwrap().clone(), false).unwrap();
            let cost = edit::validate_pipeline(&req, false).unwrap();
            let (p, charge) = group
                .preview(&req, scope, Budget::new(&req.args), &Scan::new(None), cost)
                .unwrap();
            assert_eq!(charge, 35);
            req.args.remove("dry_run");
            req.args.insert("if_plan".into(), p["plan"].clone());
            req.args.insert("verify".into(), true.into());
            req
        })
        .collect();
    (group, requests)
}

#[test]
fn approved_window_stays_private_and_counts_all_reads() {
    let root = tempfile::tempdir().unwrap();
    inputs(root.path(), 10);
    let scope = Scope::open(root.path(), false, None).unwrap();
    let (mut group, requests) = review(&scope, 10);
    let scan = Scan::new(Some(350));
    let mut staged = group.window(requests.iter(), &scope, &scan);
    assert_eq!(staged.len(), 8);
    assert_eq!(scan.remaining(), 70);
    let mut held = 0;
    for entry in fs::read_dir(root.path()).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(".spanpaw-")
        {
            assert!(fs::File::open(&path).is_err());
            held += 1;
        } else {
            assert_eq!(fs::read(&path).unwrap(), b"zone=before\n");
        }
    }
    assert_eq!(held, 8);
    let first = staged
        .pop_front()
        .unwrap()
        .unwrap()
        .finish(&|_| Ok(()))
        .unwrap();
    assert_eq!(first["verified"], true);
    assert_eq!(
        fs::read(root.path().join("0.cfg")).unwrap(),
        b"zone=after\n"
    );
    drop(staged);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 10);
    for i in 1..10 {
        assert_eq!(
            fs::read(root.path().join(format!("{i}.cfg"))).unwrap(),
            b"zone=before\n"
        );
    }
}

#[test]
fn window_rechecks_unchanged_stamp_and_content_under_lock() {
    let root = tempfile::tempdir().unwrap();
    inputs(root.path(), 3);
    let scope = Scope::open(root.path(), false, None).unwrap();
    let (mut group, requests) = review(&scope, 3);
    let mut staged = group.window(requests.iter(), &scope, &Scan::new(None));
    assert_eq!(staged.len(), 3);
    let path = root.path().join("1.cfg");
    let time = path.metadata().unwrap().modified().unwrap();
    fs::write(&path, b"zone=secret\n").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    staged
        .pop_front()
        .unwrap()
        .unwrap()
        .finish(&|_| Ok(()))
        .unwrap();
    let err = staged
        .pop_front()
        .unwrap()
        .unwrap()
        .finish(&|_| Ok(()))
        .unwrap_err();
    assert_eq!(err.code, "VERSION_CONFLICT");
    drop(staged);
    assert_eq!(fs::read(&path).unwrap(), b"zone=secret\n");
    assert_eq!(
        fs::read(root.path().join("2.cfg")).unwrap(),
        b"zone=before\n"
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 3);
}

#[test]
fn interruption_discards_unpublished_siblings() {
    // Test-only child exits without running Rust destructors. The caller
    // owns this directory, and verifies all three possible published prefixes.
    const CHILD: &str = "SPANPAW_TEST_WINDOW_PREFIX";
    if let Ok(prefix) = std::env::var(CHILD) {
        let root = std::env::current_dir().unwrap();
        assert!(root.join("owned-window-test").is_file());
        let scope = Scope::open(&root, false, None).unwrap();
        let (mut group, requests) = review(&scope, 8);
        let mut staged = group.window(requests.iter(), &scope, &Scan::new(None));
        assert_eq!(staged.len(), 8);
        assert!(staged.iter().all(Result::is_ok));
        for _ in 0..prefix.parse::<usize>().unwrap() {
            staged
                .pop_front()
                .unwrap()
                .unwrap()
                .finish(&|_| Ok(()))
                .unwrap();
        }
        std::process::exit(72);
    }
    for prefix in [0, 1, 7] {
        let root = tempfile::tempdir().unwrap();
        inputs(root.path(), 8);
        fs::write(root.path().join("owned-window-test"), b"").unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "transfer::edit::group::window_tests::interruption_discards_unpublished_siblings",
                "--nocapture",
            ])
            .env(CHILD, prefix.to_string())
            .current_dir(root.path())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(72));
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 9);
        for i in 0..8 {
            let expected = if i < prefix {
                "zone=after\n"
            } else {
                "zone=before\n"
            };
            assert_eq!(
                fs::read(root.path().join(format!("{i}.cfg"))).unwrap(),
                expected.as_bytes()
            );
        }
    }
}

#[test]
fn blocked_sibling_and_refused_receipt_remove_unpublished_stages() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
    for locked in [false, true] {
        let root = tempfile::tempdir().unwrap();
        inputs(root.path(), 4);
        let scope = Scope::open(root.path(), false, None).unwrap();
        let (mut group, requests) = review(&scope, 4);
        let mut queue = group.window(requests.iter(), &scope, &Scan::new(None));
        assert_eq!(queue.len(), 4);
        queue
            .pop_front()
            .unwrap()
            .unwrap()
            .finish(&|_| Ok(()))
            .unwrap();
        let held = locked.then(|| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(root.path().join("1.cfg"))
                .unwrap()
        });
        let error = queue
            .pop_front()
            .unwrap()
            .unwrap()
            .finish(&|_| if locked { Ok(()) } else { Err(Fault::budget()) })
            .unwrap_err();
        drop(held);
        if locked {
            assert_eq!(error.code, "VERSION_CONFLICT");
        } else {
            assert_eq!(error.code, Fault::budget().code);
        }
        drop(queue);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 4);
        for i in 0..4 {
            let expect = if i == 0 {
                b"zone=after\n".as_slice()
            } else {
                b"zone=before\n".as_slice()
            };
            assert_eq!(
                fs::read(root.path().join(format!("{i}.cfg"))).unwrap(),
                expect
            );
        }
    }
}

#[test]
fn isolated_edits_backups_and_large_inputs_skip_the_window() {
    let root = tempfile::tempdir().unwrap();
    inputs(root.path(), 2);
    let scope = Scope::open(root.path(), false, None).unwrap();
    let (mut group, mut requests) = review(&scope, 2);
    let scan = Scan::new(Some(70));
    assert!(group
        .window(requests.iter().take(1), &scope, &scan)
        .is_empty());
    requests[1].args.insert("backup".into(), "1.bak".into());
    assert!(group.window(requests.iter(), &scope, &scan).is_empty());
    assert_eq!(scan.remaining(), 70);
    assert_eq!(group.pending.len(), 2);
    let mut large = b"zone=before\n".to_vec();
    large.resize(128 * 1024 + 1, b'x');
    fs::write(root.path().join("1.cfg"), large).unwrap();
    let mut group = Group::new(true);
    let mut jobs = Vec::new();
    for i in 0..2 {
        let args =
            json!({"resource":format!("{i}.cfg"),"old":"before","new":"after","dry_run":true});
        let mut req = Request::parse(Op::Edit, args.as_object().unwrap().clone(), false).unwrap();
        let (p, _) = group
            .preview(
                &req,
                &scope,
                Budget::new(&req.args),
                &Scan::new(None),
                EditScan::Text,
            )
            .unwrap();
        req.args.remove("dry_run");
        req.args.insert("if_plan".into(), p["plan"].clone());
        req.args.insert("verify".into(), true.into());
        jobs.push(req);
    }
    assert!(group.window(jobs.iter(), &scope, &scan).is_empty());
    assert_eq!(scan.remaining(), 70);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}
