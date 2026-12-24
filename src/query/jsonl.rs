//! Scan whole UTF-8 JSONL windows for exact counts and exports. Readers stay
//! on the calling thread. Workers only see immutable bytes and local predicates.
//! Retry an uncertain window through Records::next with its original row numbers.
use super::{json_filter, pointer::Matcher, Condition, Records};
use crate::{encoding::Encoding, error::Result, page::Histogram, source::Input};
use memchr::{memchr, memchr_iter, memrchr};
use std::thread;

pub(crate) const WINDOW: usize = 4 << 20;
const MIN_WINDOW: usize = 2 << 20;

// On wide rows the sequential visitor is already close to the cost of
// getting bytes into memory. Use the initial read as a cheap density probe.
fn dense_prefix(bytes: &[u8], filtering: bool) -> bool {
    let prefix = &bytes[..bytes.len().min(crate::source::BLOCK)];
    let width = if filtering { 512 } else { 256 };
    let rows = prefix.len().div_ceil(width);
    rows > 0 && memchr_iter(b'\n', prefix).nth(rows - 1).is_some()
}
// At most four workers, each with 256 KiB of coalesced local hit positions.
const MAX_RUNS: usize = 16384;

#[derive(Debug, PartialEq)]
struct Run {
    start: u32,
    end: u32,
    first: u32,
    count: u32,
}

#[derive(Default)]
struct Block {
    rows: u32,
    matches: u32,
    counts: Vec<u64>,
    hits: Vec<Run>,
    ranks: Histogram,
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Count(Option<&'a Matcher>),
    Counts(&'a [u64], Option<&'a Matcher>),
    Hits(Option<&'a Matcher>),
    Ranks(&'a str),
}

// Workers only receive Mode. All output and mutation stay on the caller.
type Visit<'a> = dyn FnMut(u64, &[u8], u64, u64) -> Result<()> + 'a;
enum Collect<'a> {
    Count(&'a mut u64),
    Counts(&'a [u64], &'a mut [u64]),
    Ranges(&'a mut Visit<'a>),
    Ranks(&'a str, &'a mut Histogram),
}

pub(super) fn pointer_match(
    path: &Matcher,
    line: &[u8],
    filters: &mut [Condition],
) -> Option<bool> {
    let bits = path.record(line, filters)?;
    Some(bits.count_ones() as usize == filters.len())
}

fn scan(
    data: &[u8],
    base: usize,
    first: bool,
    filters: &mut [Condition],
    mode: Mode<'_>,
) -> Option<Block> {
    let mut block = Block::default();
    if let Mode::Counts(masks, _) = mode {
        block.counts.resize(masks.len(), 0);
    }
    let text = json_filter::checked_chars(data)?;
    let mut start = 0;
    for lf in memchr_iter(b'\n', data) {
        let end = lf + 1;
        // Both endpoints are LF boundaries in a checked UTF-8 window.
        let raw = &text[start..end];
        let line = if first && start == 0 {
            raw.strip_prefix('\u{feff}').unwrap_or(raw)
        } else {
            raw
        };
        let line = json_filter::within_depth(line)?;
        let hit = match mode {
            Mode::Hits(Some(path)) | Mode::Count(Some(path)) => {
                path.checked(line, filters)?.count_ones() as usize == filters.len()
            }
            Mode::Hits(None) | Mode::Count(None) => {
                json_filter::decide_checked(line, filters, false)?
            }
            Mode::Counts(masks, path) => {
                let bits = super::counts::checked(line, filters, path)?;
                super::counts::tally(bits, masks, &mut block.counts);
                false
            }
            Mode::Ranks(field) => {
                let (pass, value) = json_filter::group_checked(line, field, filters)?;
                if pass {
                    json_filter::add(&mut block.ranks, value).ok()?;
                    // Cap worker-local tables independently of the global
                    // 4,096-group limit. Retry a diverse block sequentially.
                    if block.ranks.distinct() > 256 {
                        return None;
                    }
                }
                false
            }
        };
        block.rows += 1;
        if hit && matches!(mode, Mode::Count(_)) {
            block.matches += 1;
        } else if hit {
            let pos = (base + start) as u32;
            let stop = (base + end) as u32;
            if let Some(last) = block.hits.last_mut().filter(|v| v.end == pos) {
                last.end = stop;
                last.count += 1;
            } else {
                if block.hits.len() == MAX_RUNS {
                    return None;
                }
                block.hits.push(Run {
                    start: pos,
                    end: stop,
                    first: block.rows,
                    count: 1,
                });
            }
        }
        start = end;
    }
    Some(block)
}

fn group(
    data: &[u8],
    first: bool,
    workers: &mut [Vec<Condition>],
    mode: Mode<'_>,
) -> Option<Vec<Block>> {
    let n = workers.len();
    debug_assert!(n > 0 && data.len() <= WINDOW && data.last() == Some(&b'\n'));
    thread::scope(|pool| {
        let mut pending: Vec<thread::ScopedJoinHandle<'_, Option<Block>>> =
            Vec::with_capacity(n - 1);
        let mut start = 0;
        for (i, tests) in workers.iter_mut().enumerate() {
            let split = (data.len() * (i + 1) / n).max(start);
            let end = memchr(b'\n', &data[split..]).map_or(data.len(), |p| split + p + 1);
            let bytes = &data[start..end];
            let mut task = move || scan(bytes, start, first && start == 0, tests, mode);
            if end == data.len() {
                let last = task()?;
                let mut parts = Vec::with_capacity(pending.len() + 1);
                for job in pending {
                    parts.push(job.join().ok()??);
                }
                parts.push(last);
                return Some(parts);
            }
            pending.push(thread::Builder::new().spawn_scoped(pool, task).ok()?);
            start = end;
        }
        None
    })
}

impl Records {
    /// Invoke the visitor only after every part of a window is valid.
    /// Return the row count consumed, leaving a short tail or an unsupported
    /// window to the ordinary parser. The visitor gets physical byte offset,
    /// original bytes, first row (one-based), and contiguous hit count.
    pub(crate) fn jsonl_prefix(
        &mut self,
        input: &mut Input,
        mut visit: impl FnMut(u64, &[u8], u64, u64) -> Result<()>,
    ) -> Result<u64> {
        if !self.metadata_only || !self.projection.is_empty() {
            return Ok(0);
        }
        self.windows(input, Collect::Ranges(&mut visit))
    }

    pub(crate) fn jsonl_count(&mut self, input: &mut Input, matches: &mut u64) -> Result<u64> {
        if !self.metadata_only || !self.projection.is_empty() {
            return Ok(0);
        }
        self.windows(input, Collect::Count(matches))
    }

    pub(super) fn jsonl_counts(
        &mut self,
        input: &mut Input,
        masks: &[u64],
        counts: &mut [u64],
    ) -> Result<u64> {
        self.windows(input, Collect::Counts(masks, counts))
    }

    pub(crate) fn jsonl_groups(
        &mut self,
        input: &mut Input,
        field: &str,
        totals: &mut Histogram,
    ) -> Result<u64> {
        if self.pointers || self.first_only || self.projection.len() != 1 {
            return Ok(0);
        }
        self.windows(input, Collect::Ranks(field, totals))
    }

    fn windows(&mut self, input: &mut Input, mut collect: Collect<'_>) -> Result<u64> {
        let len = input.len.unwrap_or(0);
        if len < WINDOW as u64
            || self.columns.is_some()
            || self.editing
            || self.pointers && self.compiled.is_none()
            || self.filters.len() > 64
            || input.position() != 0
            || input.file().is_none()
            || !input.can_scan_all()
            || input.encoding()? != Encoding::Utf8
            || !dense_prefix(
                input.fill()?,
                matches!(collect, Collect::Ranks(..)) || !self.filters.is_empty(),
            )
        {
            return Ok(0);
        }
        let workers = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        if workers < 2 {
            return Ok(0);
        }
        let mode = match collect {
            Collect::Count(_) => Mode::Count(self.compiled.as_ref()),
            Collect::Counts(masks, _) => Mode::Counts(masks, self.compiled.as_ref()),
            Collect::Ranges(_) => Mode::Hits(self.compiled.as_ref()),
            Collect::Ranks(field, _) => Mode::Ranks(field),
        };
        let mut filters = vec![self.filters.clone(); workers];
        let mut rows = 0;
        while len - input.position() >= MIN_WINDOW as u64 {
            let pos = input.position();
            let end = pos + ((len - pos).min(WINDOW as u64));
            let buf = input.window(WINDOW, end)?;
            let Some(lf) = memrchr(b'\n', buf) else {
                break;
            };
            // Do not split an unfinished record or skip normal handling of
            // a NUL byte. Every selected row must obey the 8 MiB line limit.
            let data = &buf[..=lf];
            if data.len() < MIN_WINDOW / 2 || memchr(0, data).is_some() {
                break;
            }
            let Some(blocks) = group(data, pos == 0, &mut filters, mode) else {
                break;
            };
            for block in blocks {
                match &mut collect {
                    Collect::Count(total) => **total += u64::from(block.matches),
                    Collect::Counts(_, totals) => {
                        for (total, hits) in totals.iter_mut().zip(block.counts) {
                            *total += hits;
                        }
                    }
                    Collect::Ranks(_, totals) => {
                        self.matched |= block.ranks.has_matches();
                        self.projection[0].seen |= block.ranks.distinct() != 0;
                        totals.merge(block.ranks)?;
                    }
                    Collect::Ranges(visit) => {
                        for hit in block.hits {
                            visit(
                                pos + u64::from(hit.start),
                                &data[hit.start as usize..hit.end as usize],
                                rows + u64::from(hit.first),
                                u64::from(hit.count),
                            )?;
                        }
                    }
                }
                rows += u64::from(block.rows);
            }
            self.scanned = true;
            for local in &filters {
                for (dst, src) in self.filters.iter_mut().zip(local) {
                    dst.field.seen |= src.field.seen;
                }
            }
            input.advance(lf + 1);
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn filters(expr: &str, pointers: bool) -> Vec<Vec<Condition>> {
        (0..4)
            .map(|_| vec![Condition::parse(&json!(expr), pointers, true).unwrap()])
            .collect()
    }

    #[test]
    fn count_only_never_materializes_disjoint_ranges() {
        let input = b"{\"a\":1}\n{\"a\":0}\n".repeat(70000);
        let mut workers = filters("a=1", false);
        // A count shouldn't fall back just because tiny alternating rows
        // would exceed the run-list bound for retaining byte positions.
        let counts = group(&input, true, &mut workers, Mode::Count(None)).unwrap();
        assert!(counts.iter().all(|b| b.hits.capacity() == 0));
        assert_eq!(counts.iter().map(|b| b.matches).sum::<u32>(), 70000);
        assert_eq!(counts.iter().map(|b| b.rows).sum::<u32>(), 140000);
        assert!(group(&input, true, &mut workers, Mode::Hits(None)).is_none());
    }

    #[test]
    fn ranks_reject_uncertain_chunks_and_keep_local_state_bounded() {
        let mut workers = vec![vec![]; 4];
        let raw = "{\"x\":\"a\"}\n{\"x\":null}\n{}\n".repeat(500);
        let parts = group(raw.as_bytes(), true, &mut workers, Mode::Ranks("x")).unwrap();
        assert_eq!(parts.iter().map(|b| b.rows).sum::<u32>(), 1500);
        assert!(parts
            .iter()
            .all(|b| b.hits.is_empty() && b.ranks.distinct() == 2));
        for tail in [
            r#"{"x":{}}"#,
            r#"{"x":1,"bad":"\ud800"}"#,
            r#"{"x":0} garbage"#,
        ] {
            let data = format!("{raw}{tail}\n");
            assert!(group(data.as_bytes(), false, &mut workers, Mode::Ranks("x")).is_none());
        }
        let keys = (0..4096)
            .map(|n| format!("{{\"x\":{n}}}\n"))
            .collect::<String>();
        assert!(group(keys.as_bytes(), false, &mut workers, Mode::Ranks("x")).is_none());
    }

    #[test]
    fn small_and_wide_probes_do_not_request_extra_workers() {
        assert!(!dense_prefix(&[], true));
        for (width, expected) in [
            (128, (true, true)),
            (512, (true, false)),
            (8192, (false, false)),
        ] {
            let mut row = vec![b'x'; width];
            row[width - 1] = b'\n';
            let block = row.repeat(crate::source::BLOCK / width);
            assert_eq!(
                (dense_prefix(&block, true), dense_prefix(&block, false)),
                expected
            );
        }
    }

    #[test]
    fn complete_blocks_preserve_order_bom_sparse_keys_and_coalesced_offsets() {
        let first = b"\xef\xbb\xbf {\"status\":503}\r\n";
        let second = b"{\"status\":200,\"status\":500}\n";
        let missing = b"{\"irrelevant\":0}\n";
        let skipped = b"{\"status\":200}\n";
        let input = [
            &first[..],
            second,
            &missing.repeat(67),
            &skipped.repeat(17),
            second,
        ]
        .concat();
        let mut rules = filters("status>=500", false);
        let parts = group(&input, true, &mut rules, Mode::Hits(None)).expect("validated records");
        let mut result = Vec::new();
        let mut rows = 0;
        let mut runs = Vec::new();
        for block in parts {
            for run in block.hits {
                result.extend_from_slice(&input[run.start as usize..run.end as usize]);
                runs.push((rows + run.first, run.count));
            }
            rows += block.rows;
        }
        assert_eq!(result, [&first[..], second, second].concat());
        assert_eq!(rows, 87);
        assert_eq!(runs, [(1, 2), (87, 1)]);
        assert!(rules.iter().any(|local| local[0].field.seen));
        assert!(group(&input, false, &mut rules, Mode::Hits(None)).is_none());
    }

    #[test]
    fn counting_skips_escaped_keys_but_rejects_invalid_unused_values() {
        let good = b"{\"\\u0069d\":9007199254740993,\"text\":\"\\\\\\\"\"}\r\n".repeat(1000);
        let mut empty = vec![Vec::new(); 3];
        let parsed =
            group(&good, true, &mut empty, Mode::Hits(None)).expect("count validated objects");
        assert_eq!(parsed.iter().map(|b| b.rows).sum::<u32>(), 1000);
        for bad in [
            b"{\"note\":\"\\ud800\"}\n".as_slice(),
            b"{\"note\":\"\xff\"}\n",
            b"[1,2]\n",
            b"{\"note\":0x00}\n",
            b"{\"note\":{},}\n",
        ] {
            let raw = [&good[..], bad, &good[..]].concat();
            assert!(group(&raw, true, &mut empty, Mode::Hits(None)).is_none());
        }
        let nested = format!("{{\"note\":{}1{}}}\n", "[".repeat(127), "]".repeat(127));
        assert!(group(nested.as_bytes(), true, &mut empty, Mode::Hits(None)).is_none());
    }

    #[test]
    fn mixed_pointers_share_one_compiled_filter_across_rows() {
        use crate::{
            contract::{Op, Request},
            scope::Scope,
            source::{Input, Scan},
        };
        let tmp = tempfile::tempdir_in(
            std::env::var_os("TEST_TMPDIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir),
        )
        .unwrap();
        std::fs::write(tmp.path().join("input.jsonl"), b"").unwrap();
        let scope = Scope::open(tmp.path(), false, None).unwrap();
        let mut input = Input::open(&scope, "input.jsonl", Scan::new(None), None).unwrap();
        let args = json!({"resource":"input.jsonl","count":true,"pointers":true,
            "where":["/http/status >= 500","/http/ms < 800","/a~1b/1/~0v === null","service = web","/http/status !== 502"]});
        let req = Request::parse(Op::Query, args.as_object().unwrap().clone(), false).unwrap();
        let records = Records::new(&mut input, "jsonl", &req).unwrap();
        let path = records
            .compiled
            .as_ref()
            .expect("plan the requested branches");
        let rows = [
            r#"{"http":{"status":503,"ms":17},"a/b":[0,{"~v":null}],"service":"web"}"#,
            r#"{"http":{"status":503},"http":{"ms":25},"service":"web"}"#,
            r#"{"http":{"ms":12,"ms":1000,"status":502},"service":"api","a/b":[]}"#,
            r#"{"http":{"ms":0.5,"status":9007199254740993},"a/b":{"1":{"~v":null}}}"#,
            r#"{"http":{"status":503,"ms":-0},"http":{},"service":"web","service":null}"#,
            r#"{"http":{"status":200,"ms":900},"extra":[{"x":"ok"}]}"#,
            r#"{}"#,
        ];
        for row in rows {
            let mut reference = records.filters.clone();
            let obj = super::super::json_value(row.as_bytes(), "row").unwrap();
            let mut want = 0;
            for (i, test) in reference.iter_mut().enumerate() {
                if test
                    .field
                    .lookup(&obj)
                    .is_some_and(|v| test.matches_json(v))
                {
                    want |= 1 << i;
                }
            }
            let mut tests = records.filters.clone();
            let got = super::super::counts::checked(row, &mut tests, Some(path));
            assert_eq!(got, Some(want), "{row}");
            for (test, expected) in tests.iter().zip(reference) {
                assert_eq!(test.field.seen, expected.field.seen, "{row}");
            }
        }
        let data = (rows.join("\n") + "\n").repeat(200);
        let mut workers = vec![records.filters.clone(); 4];
        let parts = group(
            data.as_bytes(),
            true,
            &mut workers,
            Mode::Counts(&[1, 2, 4, 8, 31], Some(path)),
        )
        .unwrap();
        let full: u64 = parts.iter().map(|p| p.counts[4]).sum();
        assert_eq!(full, 200);
        for bad in [
            r#"{"http":{"ms":1},"bad":"\ud800"}"#,
            r#"{"http":{}} more"#,
            "null",
            r#"{"ok":3,}"#,
        ] {
            let input = format!("{data}{bad}\n");
            assert!(group(
                input.as_bytes(),
                true,
                &mut workers,
                Mode::Count(Some(path))
            )
            .is_none());
        }
    }

    #[test]
    fn uncertain_rows_fall_back_without_leaking_matches() {
        let mut rules = filters("/a/0>=500", true);
        let path = Matcher::new(&rules[0]).unwrap();
        let data = b"{\"a\":[500]}\n{\"b\":[]}\n".repeat(128);
        let groups = group(&data, false, &mut rules, Mode::Hits(Some(&path))).unwrap();
        assert_eq!(
            groups.iter().map(|block| block.hits.len()).sum::<usize>(),
            128
        );
        for suffix in [
            "{\"a\":1,}\n",
            "null\n",
            "{\"a\":[999]} garbage\n",
            "{\"a\":[999],\"s\":\"\\ud888\"}\n",
        ] {
            let invalid = [data.as_slice(), suffix.as_bytes()].concat();
            assert!(group(&invalid, false, &mut rules, Mode::Hits(Some(&path))).is_none());
        }
    }
}
