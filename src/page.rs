//! Cursor encoding and final response sizing. No cursor grants access.
mod full;
mod groups;
mod packed;
use crate::{
    budget::{Budget, Payload},
    contract::Request,
    error::{Fault, Result},
    tokens::Prefix,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
pub(crate) use groups::Histogram;
use packed::Layout;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Default)]
pub struct Pos {
    pub index: u64,
    pub offset: u64,
    pub other: u64,
    pub fragment: u64,
}

/// Common items need no per-row JSON maps. Field order
/// matches the canonical serialization used for cursor fragments.
#[derive(Serialize)]
#[serde(untagged)]
pub enum At {
    Line { line: u64 },
    Row { row: u64 },
    LineRange { end: u64, line: u64, start: u64 },
    ReverseLine { end: u64, from_end: u64, start: u64 },
    RecordRange { end: u64, row: u64, start: u64 },
}

#[derive(Serialize)]
pub struct ByteRange {
    pub end: u64,
    pub start: u64,
}

#[derive(Serialize)]
pub struct ByteOffsets {
    pub offsets: Vec<u64>,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Item {
    Located {
        at: At,
        value: Value,
    },
    Position {
        at: At,
    },
    ByteDiff {
        at: ByteRange,
        left_b64: String,
        right_b64: String,
    },
    SparseDiff {
        at: ByteOffsets,
        left_b64: String,
        right_b64: String,
    },
    Other(Value),
}

impl From<Value> for Item {
    fn from(value: Value) -> Self {
        Self::Other(value)
    }
}

impl Item {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Located { value, .. } => value.as_str(),
            Self::Position { .. } | Self::ByteDiff { .. } | Self::SparseDiff { .. } => None,
            Self::Other(item) => item["value"].as_str(),
        }
    }
}

/// Count JSON bytes, retaining only the interval needed for one page or fragment.
/// Escapes and offsets come from the same serializer used by the transport.
struct Window {
    start: usize,
    cap: usize,
    size: usize,
    data: Vec<u8>,
}

impl Window {
    fn new(start: usize, cap: usize) -> Self {
        Self {
            start,
            cap,
            size: 0,
            data: Vec::new(),
        }
    }
    fn append(&mut self, item: &Item, layout: Layout<'_>) -> Result<()> {
        match layout {
            Layout::Objects => serde_json::to_writer(self, item),
            Layout::Rows(fields) => serde_json::to_writer(self, &packed::Row(item, fields)),
            Layout::Lines => {
                let Item::Located {
                    at: At::Line { .. },
                    value: Value::String(text),
                } = item
                else {
                    return Err(Fault::data("Expected a consecutive line."));
                };
                serde_json::to_writer(self, text)
            }
        }
        .map_err(|_| Fault::data("Could not serialize the item."))
    }
    fn encode(item: &Item, start: usize, cap: usize, layout: Layout<'_>) -> Result<Self> {
        let mut out = Self::new(start, cap);
        out.append(item, layout)?;
        Ok(out)
    }
}

impl std::io::Write for Window {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.data.len() < self.cap {
            let skip = self.start.saturating_sub(self.size).min(bytes.len());
            let take = (self.cap - self.data.len()).min(bytes.len() - skip);
            self.data.extend_from_slice(&bytes[skip..skip + take]);
        }
        self.size += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[derive(Clone)]
pub struct Page {
    base: Value,
    empty_len: usize,
    binding: [u8; 32],
    pub resume: Option<Pos>,
    budget: Budget,
    stream: bool,
    compact: bool,
    packed: bool,
    first_only: bool,
    limit: usize,
}
#[derive(Clone, Copy)]
enum End {
    Done,
    More(Pos),
    Partial,
}

/// A bounded lookahead window. Document readers discover omissions as they
/// scan. Attach those annotations before doing the final budget/fragment fit.
pub(crate) struct Collected {
    first: Option<Item>,
    count: usize,
    positions: Vec<(Pos, usize)>,
    items: Window,
    end: End,
}

impl Collected {
    /// Charge item bytes beyond a file's fair share to the entire batch,
    /// even when those items do not form a complete page.
    pub(crate) fn extra_bytes(&self, share: Budget) -> usize {
        self.items.size.saturating_sub(share.encoded_limit())
    }
}

impl Page {
    pub fn new(
        req: &Request,
        budget: Budget,
        view: &str,
        version: Option<&str>,
        right: Option<&str>,
    ) -> Result<Self> {
        let mut base = json!({"v":1,"op":req.op.name(),"resource":req.resource(),"version":version,"view":view,"items":[],"state":"done","next":null});
        req.describe_member(&mut base);
        let first_only = req.args.contains_key("first");
        if first_only {
            base["first"] = true.into();
        }
        if let Some(other) = right {
            base["other"] = json!(req.s("other"));
            base["other_version"] = other.into();
        }
        let packed = packed::describe(req, view, &mut base)?;
        let empty = base.to_string();
        let binding = Sha256::new()
            // This v1 domain separator is part of saved cursors, independent of branding.
            .chain_update(b"AgentIO/v1\0")
            .chain_update(req.binding())
            .chain_update(&empty)
            .finalize()
            .into();
        // Bind even the request details omitted from the compact wire format.
        let compact = req.args.contains_key("compact");
        // Bind the same logical request as a standalone read. From here on
        // the page budget should pay for exactly the fields we will send.
        let empty_len = if compact || req.batch_item {
            let fields = base.as_object_mut().expect("page envelope");
            if compact {
                for key in ["op", "other", "view"] {
                    fields.remove(key);
                }
                if !req.batch_item {
                    fields.remove("resource");
                }
            }
            if req.batch_item {
                for key in ["v", "op", "next"] {
                    fields.remove(key);
                }
            }
            base.to_string().len()
        } else {
            empty.len()
        };
        let mut page = Self {
            base,
            compact,
            packed,
            empty_len,
            binding,
            resume: None,
            budget,
            stream: version.is_none(),
            first_only,
            limit: req.item_limit() as usize,
        };
        // Naming the same member explicitly does not change the selection.
        if req.inferred_member_name {
            page.annotate(json!({"name_encoding_inferred":true}));
        }
        if let Some(cursor) = req.s("cursor") {
            let pos = page.parse(cursor)?;
            page.resume = Some(pos);
            // Bind the original selection, then size the envelope for this
            // page's actual line number (including on a fragmented line).
            if let Some(first) = page.base.get_mut("first_line") {
                *first = pos.index.checked_add(1).ok_or_else(Fault::stale)?.into();
                page.empty_len = page.base.to_string().len();
            }
        }
        Ok(page)
    }
    fn token(&self, pos: Pos) -> String {
        let mut data = [0u8; 48];
        // Retain the v1 layout by default. Compact positions use the smallest
        // common byte width for all four counters and the same 16-byte check.
        let width = if self.compact {
            let max_bits = pos.index | pos.offset | pos.other | pos.fragment | 1;
            (max_bits.ilog2() as usize / 8) + 1
        } else {
            8
        };
        let size = width * 4;
        for (slot, n) in data[..size].chunks_exact_mut(width).zip([
            pos.index,
            pos.offset,
            pos.other,
            pos.fragment,
        ]) {
            slot.copy_from_slice(&n.to_le_bytes()[..width]);
        }
        let checksum = Sha256::new()
            .chain_update(self.binding)
            .chain_update(&data[..size])
            .finalize();
        data[size..size + 16].copy_from_slice(&checksum[..16]);
        URL_SAFE_NO_PAD.encode(&data[..size + 16])
    }
    /// Untrusted scheduling hint for which already-checked handles to keep
    /// open. Never use it to seek, skip a version check or resume a page.
    pub(crate) fn retention_hint(cursor: &str) -> Option<u64> {
        Self::fields(cursor).ok().map(|pos| pos.other)
    }
    fn fields(cursor: &str) -> Result<Pos> {
        if !(27..=64).contains(&cursor.len()) {
            return Err(Fault::stale());
        }
        let data = URL_SAFE_NO_PAD.decode(cursor).map_err(|_| Fault::stale())?;
        if !(20..=48).contains(&data.len()) || data.len() % 4 != 0 {
            return Err(Fault::stale());
        }
        let width = (data.len() - 16) / 4;
        let at = |i: usize| {
            let mut buf = [0; 8];
            buf[..width].copy_from_slice(&data[i * width..(i + 1) * width]);
            u64::from_le_bytes(buf)
        };
        Ok(Pos {
            index: at(0),
            offset: at(1),
            other: at(2),
            fragment: at(3),
        })
    }
    fn parse(&self, cursor: &str) -> Result<Pos> {
        if self.stream || (!self.compact && cursor.len() != 64) {
            return Err(Fault::stale());
        }
        let pos = Self::fields(cursor)?;
        if self.token(pos) != cursor {
            return Err(Fault::stale());
        }
        Ok(pos)
    }
    fn more(&self, pos: Pos) -> End {
        if self.stream {
            End::Partial
        } else {
            End::More(pos)
        }
    }
    fn envelope(&self, end: End) -> Value {
        let mut out = self.base.clone();
        match end {
            End::More(pos) => {
                out["state"] = "more".into();
                out["next"] = self.token(pos).into();
            }
            End::Partial => out["state"] = "partial".into(),
            End::Done => {}
        }
        out
    }

    /// Counts have no cursors. Report the assumptions behind the total
    /// without changing the wire format or bindings of ordinary pages.
    pub fn describe_count(&mut self, records: &crate::query::Records) {
        records.describe_table(&mut self.base);
    }

    /// Only the already computed window may be published on this call.
    pub fn cap_items(&mut self, available: usize) {
        debug_assert!(available > 0);
        self.limit = self.limit.min(available);
    }
    pub fn annotate(&mut self, fields: Value) {
        let Value::Object(extra) = fields else {
            unreachable!()
        };
        self.base.as_object_mut().unwrap().extend(extra);
        self.empty_len = self.base.to_string().len();
    }

    pub fn document(&mut self, view: &str, count: usize) {
        self.base["text_only"] = true.into();
        if view == "pages" {
            self.base["page_count"] = count.into();
        } else {
            self.base["paragraph_count"] = count.into();
            self.base["story"] = "main".into();
        }
        self.empty_len = self.base.to_string().len();
    }

    pub fn partial_count(
        mut self,
        group: Option<&str>,
        dialect: Option<crate::delimited::Dialect>,
    ) -> Result<Payload> {
        if let Some(table) = dialect {
            table.describe(&mut self.base);
        }
        match group {
            Some(_) => self.grouped(|_| Err(Fault::scan())),
            None => self.count_result(0, false),
        }
    }

    pub fn count(&self, next: impl FnMut() -> Result<bool>) -> Result<Payload> {
        self.count_after(0, next)
    }

    pub fn count_after(
        &self,
        mut total: u64,
        mut next: impl FnMut() -> Result<bool>,
    ) -> Result<Payload> {
        let end = loop {
            match next() {
                Ok(true) => total += 1,
                Ok(false) => break End::Done,
                Err(e) if e.code == "SCAN_LIMIT" => break End::Partial,
                Err(e) => return Err(e),
            }
        };
        self.count_result(total, matches!(end, End::Done))
    }

    /// Keep the logical view and extraction coverage for a selected
    /// pipeline result. Version and count come from the verified step.
    pub(crate) fn into_coverage(mut self) -> Value {
        let metadata = self.base.as_object_mut().expect("page envelope");
        for key in ["v", "op", "resource", "version", "items", "state", "next"] {
            metadata.remove(key);
        }
        self.base
    }

    pub fn count_result(&self, total: u64, exact: bool) -> Result<Payload> {
        let mut body = self.envelope(if exact { End::Done } else { End::Partial });
        body["count"] = total.into();
        body["exact"] = exact.into();
        self.pack_summary(body)
    }

    fn pack_summary(&self, body: Value) -> Result<Payload> {
        self.pack_page(body, &[], None).ok_or_else(Fault::budget)
    }

    fn layout(&self) -> Layout<'_> {
        if !self.packed {
            Layout::Objects
        } else if self.base.get("first_line").is_some() {
            Layout::Lines
        } else {
            Layout::Rows(
                self.base
                    .get("value_fields")
                    .and_then(Value::as_array)
                    .map_or(&[][..], Vec::as_slice),
            )
        }
    }

    /// Keep the lookahead position, even when a smaller budget moves a whole item
    /// to the next page. Never speculatively read beyond a stream's item limit.
    pub fn collect<T: Into<Item>>(
        &self,
        next: impl FnMut() -> Result<Option<(Pos, T)>>,
    ) -> Result<Payload> {
        self.finish(self.gather(next)?)
    }

    pub(crate) fn gather<T: Into<Item>>(
        &self,
        mut next: impl FnMut() -> Result<Option<(Pos, T)>>,
    ) -> Result<Collected> {
        let layout = self.layout();
        let mut first = None;
        let mut count = 0;
        let mut positions = Vec::new();
        let offset = self.resume.map_or(0, |p| p.fragment);
        let mut items = Window::new(
            0,
            self.budget.encoded_limit().saturating_sub(self.empty_len),
        );
        let end = loop {
            let full = count >= self.limit
                || count != 0 && (self.empty_len + items.size >= self.budget.bytes || offset != 0);
            if self.stream && full {
                break End::Partial;
            }
            match next() {
                Ok(None) => break End::Done,
                Err(e) if e.code == "SCAN_LIMIT" => break End::Partial,
                Err(e) => return Err(e),
                Ok(Some((pos, _))) if full => break self.more(pos),
                Ok(Some((pos, item))) => {
                    let item = item.into();
                    // Keep only prefix boundaries that can fit and the next
                    // position for a possible fragment of the first item.
                    if items.size <= items.cap || count < 2 {
                        positions.push((pos, items.size));
                    }
                    if offset != 0
                        || item.text().is_some_and(|s| {
                            s.len()
                                >= self
                                    .budget
                                    .bytes
                                    .saturating_sub(self.empty_len + items.size)
                        })
                    {
                        items.size = self.budget.bytes + 1;
                    } else {
                        // Still count and validate the original lookahead even
                        // when the token limit rules out retaining more bytes.
                        items.append(&item, layout)?;
                        // Account for separators, using the final comma's
                        // position for the LF required by the wire budget.
                        if items.size < items.cap {
                            items.data.push(b',');
                        }
                        items.size += 1;
                    }
                    if first.is_none() {
                        first = Some(item);
                    }
                    count += 1;
                    // A first-match selection is complete here. Unlike a page
                    // limit, it never needs a second match to establish "more".
                    // A large first item can still span multiple fragments.
                    if self.first_only {
                        break End::Done;
                    }
                }
            }
        };
        Ok(Collected {
            first,
            count,
            positions,
            items,
            end,
        })
    }

    pub(crate) fn with_budget(mut self, budget: Budget) -> Self {
        self.budget = budget;
        self
    }

    pub(crate) fn finish(&self, collected: Collected) -> Result<Payload> {
        self.pack_window(&collected)
    }

    /// Keep the ordinary page. A batch can also try a complete result from
    /// the same bytes, without another scan or another round of pagination.
    pub(crate) fn finish_batch(
        mut self,
        hits: Collected,
        share: Budget,
    ) -> (Result<Payload>, Option<Payload>) {
        let ceiling = std::mem::replace(&mut self.budget, share);
        let page = self.pack_window(&hits);
        let clipped = match &page {
            Ok(p) => p.next().is_some(),
            Err(e) => e.code == "BUDGET_TOO_SMALL",
        };
        if !clipped
            || !matches!(hits.end, End::Done)
            || (ceiling.bytes == share.bytes && ceiling.tokens == share.tokens)
        {
            return (page, None);
        }
        self.budget = ceiling;
        let whole = if hits.first.is_none() {
            self.pack_summary(self.envelope(End::Done)).ok()
        } else {
            self.try_items(End::Done, &hits.items, hits.items.size, None)
        };
        (page, whole)
    }

    fn pack_window(&self, collected: &Collected) -> Result<Payload> {
        let Collected {
            ref first,
            count,
            ref positions,
            ref items,
            end,
        } = *collected;
        let offset = self.resume.map_or(0, |p| p.fragment);
        let Some(first) = first else {
            if self.resume.is_some() && matches!(end, End::Done) {
                return Err(Fault::stale());
            }
            let mut envelope = self.envelope(end);
            if let Some(first) = envelope.get_mut("first_line") {
                *first = Value::Null;
            }
            return self.pack_summary(envelope);
        };
        if offset == 0 {
            if let Some(mut body) = self.try_items(end, items, items.size, None) {
                if count == self.limit {
                    body.mark_item_limit();
                }
                return Ok(body);
            }
            // Keep the same probes even with a token cap: the cursor itself
            // can change token count. Each probe reuses serialized item bytes.
            let mut best = None;
            let mut prefix = Prefix::default();
            let mut low = 0;
            let mut high = count;
            let mut n = high - 1;
            while low + 1 < high {
                let body = positions.get(n).and_then(|&(pos, len)| {
                    self.try_items(self.more(pos), items, len, Some(&mut prefix))
                });
                if body.is_some() {
                    best = body;
                    low = n;
                } else {
                    high = n;
                }
                n = (low + high) / 2;
            }
            if let Some(body) = best {
                return Ok(body);
            }
        }
        let after = positions.get(1).map_or(end, |&(pos, _)| self.more(pos));
        // A tiny but valid fragment can cost hundreds of round trips if
        // every page repeats the optional ZIP listing details.
        let mut lean;
        let page = if self.base["names_only"] == true {
            lean = self.clone();
            crate::archive::omit_listing_details(&mut lean.base);
            &lean
        } else {
            self
        };
        page.fragment(positions[0].0, first, offset, after)
    }

    fn try_items(
        &self,
        end: End,
        items: &Window,
        size: usize,
        prefix: Option<&mut Prefix>,
    ) -> Option<Payload> {
        if size > items.cap {
            return None;
        }
        self.pack_page(self.envelope(end), &items.data[..size - 1], prefix)
    }

    fn pack_page(
        &self,
        mut envelope: Value,
        items: &[u8],
        mut prefix: Option<&mut Prefix>,
    ) -> Option<Payload> {
        let mut fit = |fields: &Value| {
            let mut body = fields.to_string();
            if !items.is_empty() {
                if body.len() + items.len() >= self.budget.encoded_limit() {
                    return None; // Reserve the final LF.
                }
                // Only splice complete, previously serialized JSON values into the
                // envelope's own empty array. Quotes inside strings are escaped.
                const SLOT: &str = r#""items":[]"#;
                let at = body.find(SLOT).expect("items array") + SLOT.len() - 1;
                body.insert_str(
                    at,
                    std::str::from_utf8(items).expect("complete item prefix"),
                );
            }
            self.budget
                .pack_encoded(body, fields, prefix.as_deref_mut())
        };
        loop {
            if let Some(payload) = fit(&envelope) {
                return Some(payload);
            }
            if !crate::archive::trim_listing(&mut envelope) {
                return None;
            }
        }
    }

    fn fragment(&self, mut pos: Pos, item: &Item, offset: u64, after: End) -> Result<Payload> {
        let at = match item {
            Item::Located { at, .. } | Item::Position { at } => json!(at),
            Item::ByteDiff { at, .. } => {
                // Only a cursor within a run needs its length. Leave whole
                // item cursors byte-for-byte compatible with earlier clients.
                pos.offset = at.end - at.start;
                json!(at)
            }
            Item::SparseDiff { at, .. } => {
                // A fragment must not repeat hundreds of offsets. Pin the
                // original scan extent so a new budget cannot regroup bytes.
                let first = at.offsets[0];
                pos.offset = at.offsets[at.offsets.len() - 1] - first + 1;
                json!({"byte":first})
            }
            Item::Other(item) => item["at"].clone(),
        };
        let start = usize::try_from(offset).map_err(|_| Fault::stale())?;
        let cap = if self.compact {
            self.budget.encoded_limit()
        } else {
            self.budget.base64_input_limit()
        };
        let window = Window::encode(item, start, cap, self.layout())?;
        if start >= window.size {
            return Err(Fault::stale());
        }
        let available = window.size - start;
        if self.compact {
            return self.text_fragment(
                Pos {
                    fragment: offset,
                    ..pos
                },
                &at,
                &window.data,
                available,
                after,
            );
        }
        self.fit_data(&window.data, available, |n| {
            let last = n == available;
            pos.fragment = offset + n as u64;
            let mut out = self.envelope(if last { after } else { self.more(pos) });
            out["fragment"] = json!({"at":at, "offset":offset, "last":last});
            out["fragment"]["data_b64"] = "".into();
            out
        })
    }

    /// Use one UTF-8 substring of the canonical JSON item. The inner text
    /// (not its escaped representation on the wire) advances the byte offset.
    fn text_fragment(
        &self,
        pos: Pos,
        at: &Value,
        bytes: &[u8],
        available: usize,
        after: End,
    ) -> Result<Payload> {
        // Window may end in the middle of a code point. An invalid start
        // cannot come from a text cursor issued by this reader.
        let text = match std::str::from_utf8(bytes) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() => {
                std::str::from_utf8(&bytes[..e.valid_up_to()]).expect("valid prefix")
            }
            Err(_) => return Err(Fault::stale()),
        };
        let mut prefix = Prefix::default();
        let mut fit = |n: usize| {
            let last = n == available;
            let end = if last {
                after
            } else {
                self.more(Pos {
                    fragment: pos.fragment + n as u64,
                    ..pos
                })
            };
            let mut out = self.envelope(end);
            out["fragment"] = json!({"at":at,"offset":pos.fragment,"last":last,"text":&text[..n]});
            self.budget
                .pack_encoded(out.to_string(), &out, Some(&mut prefix))
        };

        let mut high = text.len();
        if high == available {
            // A terminal fragment may fit even when a shorter one with
            // another continuation token would not.
            if let Some(body) = fit(high) {
                return Ok(body);
            }
            high -= 1;
        }
        let mut low = 1;
        let mut best = None;
        while low <= high {
            let mid = low + (high - low) / 2;
            let mut end = mid;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            if end < low {
                low = mid + 1;
            } else if let Some(body) = fit(end) {
                best = Some(body);
                low = mid + 1;
            } else {
                high = end - 1;
            }
        }
        best.ok_or_else(Fault::budget)
    }

    fn fit_data(
        &self,
        bytes: &[u8],
        available: usize,
        mut make: impl FnMut(usize) -> Value,
    ) -> Result<Payload> {
        let mut high = available.min(self.budget.bytes / 4 * 3);
        let limit = self.budget.base64_input_limit();
        debug_assert!(bytes.len() >= available.min(limit));
        let count_tokens = self
            .budget
            .token_limit()
            .is_some_and(|n| n < self.budget.bytes as u64);
        if !count_tokens {
            // Base64 is JSON-safe. The last page can lose the entire cursor,
            // so try it separately. Earlier headers grow monotonically with
            // the end offset (decimal digits and compact cursor width).
            let mut room = |n| {
                let header = make(n).to_string().len();
                self.budget.bytes.saturating_sub(header + 1) / 4 * 3
            };
            if high == available && high > 0 && room(high) < high {
                high -= 1;
            }
            if high != available && high > 0 {
                let mut best = room(high).min(high);
                if best < high {
                    // Only the small difference between header lengths
                    // needs a search, independent of the raw page size.
                    high = high.min(room(1));
                    while best < high {
                        let mid = best + (high - best).div_ceil(2);
                        if room(mid) >= mid {
                            best = mid;
                        } else {
                            high = mid - 1;
                        }
                    }
                }
                high = best;
            }
            if high == 0 {
                return Err(Fault::budget());
            }
            return self
                .budget
                .pack_binary(&make(high), &bytes[..high], None)
                .ok_or_else(Fault::budget);
        }
        let mut packed = None;
        let mut prefix = Prefix::default();
        let mut low = 1;
        while low <= high {
            let n = if low == 1 && high == available {
                high
            } else {
                low + (high - low) / 2
            };
            let fits = if n > limit {
                false
            } else {
                let reuse = (n < available).then_some(&mut prefix);
                if let Some(body) = self.budget.pack_binary(&make(n), &bytes[..n], reuse) {
                    packed = Some(body);
                    true
                } else {
                    false
                }
            };
            if fits {
                low = n + 1;
            } else {
                high = n - 1;
            }
        }
        packed.ok_or_else(Fault::budget)
    }

    pub fn byte_page(
        &self,
        start: u64,
        bytes: &[u8],
        available: usize,
        complete: bool,
        limited: bool,
    ) -> Result<Payload> {
        if bytes.is_empty() {
            return self.budget.pack(self.envelope(if complete {
                End::Done
            } else {
                End::Partial
            }));
        }
        self.fit_data(bytes, available, |n| {
            let end = start + n as u64;
            let stop = if n == available && complete {
                End::Done
            } else if n == available && limited {
                End::Partial
            } else {
                self.more(Pos {
                    offset: end,
                    ..Default::default()
                })
            };
            let mut out = self.envelope(stop);
            out["items"] = json!([{"at":{"start":start,"end":end}}]);
            out["items"][0]["data_b64"] = "".into();
            out
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_page_bounds_fit_the_longest_prefix_with_few_header_probes() {
        use base64::engine::general_purpose::STANDARD;
        // Exercise decimal and compact cursor width changes as well as the
        // shorter, cursor-free envelope at the exact end of a selection.
        let data = vec![0x42; 262144];
        for (available, cap, start) in [
            (262144, 32768, 0),
            (262144, 120000, 65530),
            (390, 255, 230),
            (590, 280, 98),
            (128, 240, 99999),
            (14, 139, 252),
            (1, 150, 0),
            (1, 3, 0),
        ] {
            let page = Page {
                base: json!({}),
                empty_len: 2,
                binding: [0; 32],
                resume: None,
                budget: Budget {
                    bytes: cap,
                    tokens: None,
                },
                stream: false,
                compact: true,
                packed: false,
                first_only: false,
                limit: 1,
            };
            let build = |n: usize, encoded: String| {
                let offset = start + n as u64;
                let next = (n != available).then(|| {
                    page.token(Pos {
                        offset,
                        ..Pos::default()
                    })
                });
                json!({"end":offset,"next":next,"data_b64":encoded})
            };
            let mut probes = 0;
            let result = page.fit_data(&data, available, |n| {
                probes += 1;
                build(n, String::new())
            });
            let mut expected = available.min(cap / 4 * 3);
            while expected > 0
                && build(expected, String::new()).to_string().len() + expected.div_ceil(3) * 4
                    >= cap
            {
                expected -= 1;
            }
            if expected == 0 {
                assert!(result.is_err());
            } else {
                let actual: Value = serde_json::from_str(result.unwrap().as_json()).unwrap();
                assert_eq!(actual, build(expected, STANDARD.encode(&data[..expected])));
            }
            assert!(
                probes <= 9,
                "{probes} probes for {available} bytes under {cap}"
            );
        }
    }
}
