mod common;
use common::*;
use serde_json::json;
use std::fs;

#[test]
fn negative_numbers_are_literals_without_swallowing_flags() {
    let w = workspace();
    let d = w.path();
    let original = b"canary=-1.5\nother=-1.5\n";
    fs::write(d.join("a.conf"), original).unwrap();
    let find = run(
        d,
        &["search", ".", "-g", "*.conf", "-e", "-1.5", "--locations"],
    );
    assert_eq!(find["items"].as_array().unwrap().len(), 2);
    let one = run(
        d,
        &[
            "edit",
            "a.conf",
            "--lines",
            "1",
            "--replace",
            "-1.5",
            "-2",
            "--dry-run",
        ],
    );
    assert_eq!(one["change_count"], 1);
    let report = serde_json::to_vec(&run(
        d,
        &["search", ".", "-g", "*.conf", "-e", "canary", "--locations"],
    ))
    .unwrap();
    let options = ["pipeline", "--from-search", "-", "--replace", "-1.5", "-20"];
    let p = decode(
        &pipe(d, &[&options[..], &["--dry-run"]].concat(), &report),
        0,
    );
    assert_eq!(p["committed"], json!([]));
    for operand in [
        "--dry-run",
        "--all-matches",
        "--max-bytes=256",
        "--mistyped",
    ] {
        for op in ["edit", "pipeline"] {
            let out = cmd(d, &[op, "a.conf", "--replace", "canary", operand])
                .output()
                .unwrap();
            assert_eq!(decode(&out, 2)["error"]["code"], "INVALID_ARGUMENT");
            assert_eq!(fs::read(d.join("a.conf")).unwrap(), original);
        }
    }
    let proof = p["plan"].as_str().unwrap();
    let c = decode(
        &pipe(d, &[&options[..], &["--if-plan", proof]].concat(), &report),
        0,
    );
    assert_eq!(c["committed"], json!(["file1"]));
    assert_eq!(c["results"]["file1"]["verified"], true);
    assert_eq!(
        fs::read(d.join("a.conf")).unwrap(),
        b"canary=-20\nother=-1.5\n"
    );
}
