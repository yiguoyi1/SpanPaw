use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

pub fn workspace() -> TempDir {
    let base = std::env::var_os("TEST_TMPDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    tempfile::tempdir_in(base).unwrap()
}

pub fn cmd(root: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_spanpaw"));
    c.current_dir(root).args(args);
    c
}
pub fn pipe(root: &Path, args: &[&str], input: &[u8]) -> Output {
    let mut child = cmd(root, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let bytes = input.to_vec();
    let sender = std::thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
    let out = child.wait_with_output().unwrap();
    sender.join().unwrap();
    out
}
pub fn decode(out: &Output, exit: i32) -> Value {
    assert_eq!(out.status.code(), Some(exit), "{out:?}");
    assert_eq!(
        out.stdout.iter().filter(|&&b| b == b'\n').count(),
        1,
        "{out:?}"
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["v"], 1);
    v
}
pub fn run(root: &Path, args: &[&str]) -> Value {
    decode(&cmd(root, args).output().unwrap(), 0)
}
