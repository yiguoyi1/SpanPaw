use super::*;
use crate::source::BLOCK;
use serde_json::Value;
use std::fs;

fn workspace() -> tempfile::TempDir {
    tempfile::tempdir_in(
        std::env::var_os("TEST_TMPDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir),
    )
    .unwrap()
}

fn query(scope: &Scope, args: &Value) -> Result<(Value, u64)> {
    let req = Request::parse(Op::Query, args.as_object().unwrap().clone(), true)?;
    let scan = Scan::new(req.num("max_scan_bytes"));
    let start = scan.remaining();
    let payload = read_with_scan(&req, scope, Budget::new(&req.args), scan.clone())?;
    Ok((
        serde_json::from_str(payload.as_json()).unwrap(),
        start - scan.remaining(),
    ))
}

#[test]
fn trusted_array_pages_do_not_rescan_or_bypass_limits() {
    let dir = workspace();
    let file = dir.path().join("events.json");
    let row = "中".repeat(340);
    let mut data = "\u{feff}{\"a/b\":[\r\n".to_owned();
    for i in 0..2048 {
        if i > 0 {
            data.push_str(",\r\n");
        }
        data.push_str(&format!(r#"{{"id":{i},"obj":{{"message":"{row}"}}}}"#));
    }
    data.push_str("],\"tail\":true}");
    fs::write(&file, &data).unwrap();
    let session = Scope::open(dir.path(), true, None).unwrap();
    let mut args = json!({"resource":"events.json","array":"/a~1b","offsets":true,"compact":true,"limit":75,"select":["id"]});
    let (first, bytes) = query(&session, &args).unwrap();
    assert_eq!(bytes, data.len() as u64);
    args["cursor"] = first["next"].clone();
    args["limit"] = json!(7);
    let (second, read) = query(&session, &args).unwrap();
    assert_eq!(second["items"][0]["value"], json!({"id":75}));
    assert_eq!(second["items"][6]["at"]["row"], 82);
    let foreign = Scope::open(dir.path(), true, None).unwrap();
    assert_eq!(query(&foreign, &args).unwrap(), (second.clone(), bytes));
    let mut capped = args.clone();
    capped["max_scan_bytes"] = json!(BLOCK * 3);
    assert_eq!(query(&session, &capped).unwrap_err().code, "SCAN_LIMIT");
    if std::env::var_os("SPANPAW_NO_CACHE").is_none()
        && fs::File::open(&file)
            .ok()
            .as_ref()
            .and_then(crate::scope::change_time)
            .is_some()
    {
        assert!(
            read <= BLOCK as u64,
            "second page read {read} of {bytes} bytes"
        );
    }
    // Preserve the file id, length and mtime. A changed metadata timestamp
    // must disqualify even a genuine cursor if the suffix is now invalid.
    let old = fs::metadata(&file).unwrap().modified().unwrap();
    let changed = crate::scope::change_time(&fs::File::open(&file).unwrap());
    std::thread::sleep(std::time::Duration::from_millis(22));
    data.pop();
    data.push('!');
    fs::write(&file, &data).unwrap();
    let f = fs::File::options().write(true).open(&file).unwrap();
    f.set_modified(old).unwrap();
    drop(f);
    let now = crate::scope::change_time(&fs::File::open(&file).unwrap());
    if changed.is_none() || changed != now {
        assert!(
            query(&session, &args).is_err(),
            "invalid suffix must be revalidated"
        );
    }
}

#[test]
fn continued_arrays_keep_raw_offsets_across_large_objects_and_separators() {
    let dir = workspace();
    let session = Scope::open(dir.path(), true, None).unwrap();
    let before = format!(
        "\u{feff}{{\"rows\":[{{\"id\":0,\"x\":\"{}\"}},\r\n",
        "x".repeat(2 * BLOCK)
    );
    let header = r#"{"id":8,"x":""#;
    let object = format!(
        r#"{header}{}中😀\"}}],","id":9007199254740993,"child":{{"k":false}}}}"#,
        "a".repeat(BLOCK - header.len() - 1)
    );
    let after = r#"{"\u0069d":3,"child":null}"#;
    let doc = format!(
        r#"{before}{object},{}{after}],"more":[{{"id":55}}]}}"#,
        " \n".repeat(BLOCK)
    );
    fs::write(dir.path().join("events.json"), &doc).unwrap();
    let mut args = json!({"resource":"events.json","array":"/rows","limit":1,"offsets":true,"select":["id","child"]});
    let (first, _) = query(&session, &args).unwrap();
    args["cursor"] = first["next"].clone();
    let (second, _) = query(&session, &args).unwrap();
    assert_eq!(
        second["items"][0],
        json!({"at":{"row":2,"start":before.len(),"end":before.len()+object.len()},
        "value":{"id":9007199254740993u64,"child":{"k":false}}})
    );
    assert_eq!(query(&session, &args).unwrap().0, second);
    args["cursor"] = second["next"].clone();
    let (last, _) = query(&session, &args).unwrap();
    assert_eq!(last["items"][0]["value"], json!({"id":3,"child":null}));
    assert_eq!(last["state"], "done");
}

#[test]
fn fragments_and_sparse_columns_match_a_cold_reader() {
    let dir = workspace();
    let session = Scope::open(dir.path(), true, None).unwrap();
    let cold = Scope::open(dir.path(), false, None).unwrap();
    let prefix = format!(r#"[{{"id":1,"x":"{}"}},"#, "x".repeat(3 * BLOCK));
    let doc = format!(
        r#"{prefix}{{"id":2,"value":"{}"}},{{"id":3}}]"#,
        "[]中\\\"".repeat(700)
    );
    fs::write(dir.path().join("events.json"), doc).unwrap();
    let mut args = json!({"resource":"events.json","limit":1,"compact":true,"offsets":true,
        "select":["id","value"],"max_bytes":750});
    for page in 0..64 {
        let (reply, _) = query(&session, &args).unwrap();
        assert_eq!(reply, query(&cold, &args).unwrap().0);
        if reply["state"] == "done" {
            assert!(page > 4);
            assert_eq!(reply["items"][0]["value"], json!({"id":3}));
            return;
        }
        args["cursor"] = reply["next"].clone();
    }
    panic!("fragment cursor did not converge");
}

#[test]
fn one_row_continuations_avoid_a_full_block_for_every_short_page() {
    let dir = workspace();
    let file = dir.path().join("short.json");
    let row = "z".repeat(490);
    let raw = (0..1024)
        .map(|id| format!(r#"{{"id":{id},"name":"{row}"}}"#))
        .collect::<Vec<_>>()
        .join(",\r\n");
    fs::write(&file, format!(r#"{{"list":[{raw}]}}"#)).unwrap();
    let session = Scope::open(dir.path(), true, None).unwrap();
    let mut args =
        json!({"resource":"short.json","array":"/list","compact":true,"limit":1,"select":["id"]});
    let (mut page, _) = query(&session, &args).unwrap();
    let mut scanned = 0;
    for id in 1..=32 {
        args["cursor"] = page["next"].clone();
        let (next, read) = query(&session, &args).unwrap();
        assert_eq!(next["items"][0]["value"], json!({"id":id}));
        assert_eq!(next["items"].as_array().unwrap().len(), 1);
        scanned += read;
        page = next;
    }
    if std::env::var_os("SPANPAW_NO_CACHE").is_none()
        && fs::File::open(&file)
            .ok()
            .as_ref()
            .and_then(crate::scope::change_time)
            .is_some()
    {
        assert!(
            scanned <= 32 * 4096,
            "32 one-row pages requested {scanned} bytes"
        );
    }
}

#[test]
fn prefetch_estimate_is_not_a_boundary_for_long_rows_or_separators() {
    let dir = workspace();
    let pad = "q".repeat(200_000);
    let gap = " ".repeat(90_000);
    for (name, prefix) in [("gap.json", gap.as_str()), ("large.json", "")] {
        let raw = format!(r#"[{{"id":0}},{{"id":1}},{prefix}{{"id":2,"pad":"{pad}"}},{{"id":3}}]"#);
        fs::write(dir.path().join(name), &raw).unwrap();
        let session = Scope::open(dir.path(), true, None).unwrap();
        let mut args = json!({"resource":name,"select":["id"],"limit":1,"offsets":true});
        for id in 0..4 {
            let (page, _) = query(&session, &args).unwrap();
            let one = &page["items"][0];
            assert_eq!(one["value"], json!({"id":id}));
            let start = one["at"]["start"].as_u64().unwrap() as usize;
            let end = one["at"]["end"].as_u64().unwrap() as usize;
            assert_eq!(
                serde_json::from_str::<Value>(&raw[start..end]).unwrap()["id"],
                id
            );
            if id == 3 {
                assert_eq!(page["state"], "done");
            } else {
                args["cursor"] = page["next"].clone();
            }
        }
    }
}
