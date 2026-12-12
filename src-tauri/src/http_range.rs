//! Minimal single-range `Range: bytes=...` parsing for mp4 serving.
//! Multi-range requests and non-byte units ignore the Range header (200 OK).

/// Cap on the length of any single range returned by `parse` (used by the
/// non-streaming `gallery://` custom protocol handler, which must buffer its
/// response into a `Vec<u8>`).
pub const OPEN_END_CHUNK: u64 = 8 * 1024 * 1024;

/// Outcome of parsing a `Range` header for streaming HTTP video responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeParse {
    /// Valid single byte range `[start, end]` (inclusive), unclamped.
    Satisfiable(u64, u64),
    /// A `bytes=` range header was present but could not be satisfied for `len` (reply 416).
    Unsatisfiable,
    /// Non-byte unit or multi-range: ignore `Range` and reply 200 OK.
    Ignore,
}

/// Parse a `Range` header against a resource of `len` bytes into an inclusive
/// `(start, end)` pair, per RFC 9110 (single range only). The returned range
/// never spans more than `OPEN_END_CHUNK` bytes.
pub fn parse(header: &str, len: u64) -> Option<(u64, u64)> {
    let (start, end) = parse_unclamped(header, len)?;
    Some((start, end.min(start.saturating_add(OPEN_END_CHUNK - 1))))
}

/// Parse a `Range` header against a resource of `len` bytes without clamping
/// length, distinguishing unsatisfiable ranges (416) from ignored ones (200).
pub fn parse_streaming(header: &str, len: u64) -> RangeParse {
    let trimmed = header.trim();
    let Some(prefix) = trimmed.get(..6) else {
        return RangeParse::Ignore;
    };
    if !prefix.eq_ignore_ascii_case("bytes=") {
        return RangeParse::Ignore;
    }
    let spec = &trimmed[6..];
    if spec.contains(',') {
        return RangeParse::Ignore;
    }
    let Some((start_s, end_s)) = spec.split_once('-') else {
        return RangeParse::Unsatisfiable;
    };
    if len == 0 {
        return RangeParse::Unsatisfiable;
    }
    let (start_s, end_s) = (start_s.trim(), end_s.trim());
    if start_s.is_empty() {
        // Suffix range: last N bytes.
        let Ok(n) = end_s.parse::<u64>() else {
            return RangeParse::Unsatisfiable;
        };
        if n == 0 {
            return RangeParse::Unsatisfiable;
        }
        return RangeParse::Satisfiable(len.saturating_sub(n), len - 1);
    }
    let Ok(start) = start_s.parse::<u64>() else {
        return RangeParse::Unsatisfiable;
    };
    if start >= len {
        return RangeParse::Unsatisfiable;
    }
    let end = if end_s.is_empty() {
        len - 1
    } else {
        let Ok(parsed_end) = end_s.parse::<u64>() else {
            return RangeParse::Unsatisfiable;
        };
        parsed_end.min(len - 1)
    };
    if end < start {
        return RangeParse::Unsatisfiable;
    }
    RangeParse::Satisfiable(start, end)
}

fn parse_unclamped(header: &str, len: u64) -> Option<(u64, u64)> {
    match parse_streaming(header, len) {
        RangeParse::Satisfiable(start, end) => Some((start, end)),
        RangeParse::Unsatisfiable | RangeParse::Ignore => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_range() {
        assert_eq!(parse("bytes=0-1023", 4096), Some((0, 1023)));
    }

    #[test]
    fn open_range_is_capped() {
        assert_eq!(
            parse("bytes=100-", 1_000_000_000),
            Some((100, 99 + OPEN_END_CHUNK))
        );
    }

    #[test]
    fn open_range_clamps_to_len() {
        assert_eq!(parse("bytes=10-", 20), Some((10, 19)));
    }

    #[test]
    fn closed_range_is_capped() {
        assert_eq!(
            parse("bytes=0-999999999", 1_000_000_000),
            Some((0, OPEN_END_CHUNK - 1))
        );
        assert_eq!(
            parse(&format!("bytes=5-{}", u64::MAX), 1_000_000_000),
            Some((5, 4 + OPEN_END_CHUNK))
        );
    }

    #[test]
    fn suffix_range_is_capped() {
        let len = 1_000_000_000;
        assert_eq!(parse("bytes=-999999999", len), Some((1, OPEN_END_CHUNK)));
        // A suffix larger than the file starts at 0 and is still capped.
        assert_eq!(
            parse(&format!("bytes=-{}", u64::MAX), len),
            Some((0, OPEN_END_CHUNK - 1))
        );
    }

    #[test]
    fn range_exactly_at_the_cap_is_untouched() {
        assert_eq!(
            parse(&format!("bytes=0-{}", OPEN_END_CHUNK - 1), 1_000_000_000),
            Some((0, OPEN_END_CHUNK - 1))
        );
    }

    #[test]
    fn end_clamps_to_len() {
        assert_eq!(parse("bytes=0-999999", 100), Some((0, 99)));
    }

    #[test]
    fn suffix_range() {
        assert_eq!(parse("bytes=-500", 4096), Some((3596, 4095)));
    }

    #[test]
    fn rejects_start_past_eof() {
        assert_eq!(parse("bytes=4096-", 4096), None);
    }

    #[test]
    fn rejects_multi_range_and_garbage() {
        assert_eq!(parse("bytes=0-1,5-9", 4096), None);
        assert_eq!(parse("items=0-1", 4096), None);
        assert_eq!(parse("bytes=a-b", 4096), None);
        assert_eq!(parse("bytes=5-2", 4096), None);
        assert_eq!(parse("bytes=-0", 4096), None);
        assert_eq!(parse("bytes=0-", 0), None);
    }

    #[test]
    fn streaming_keeps_open_range_unclamped() {
        assert_eq!(
            parse_streaming("bytes=100-", 1_000_000_000),
            RangeParse::Satisfiable(100, 999_999_999)
        );
        assert_eq!(
            parse_streaming("BYTES=0-9", 100),
            RangeParse::Satisfiable(0, 9)
        );
        assert_eq!(
            parse_streaming("bytes=-500", 4096),
            RangeParse::Satisfiable(3596, 4095)
        );
    }

    #[test]
    fn streaming_distinguishes_unsatisfiable_from_ignored() {
        assert_eq!(
            parse_streaming("bytes=4096-", 4096),
            RangeParse::Unsatisfiable
        );
        assert_eq!(
            parse_streaming("bytes=5-2", 4096),
            RangeParse::Unsatisfiable
        );
        assert_eq!(parse_streaming("bytes=0-", 0), RangeParse::Unsatisfiable);
        assert_eq!(
            parse_streaming("bytes=a-b", 4096),
            RangeParse::Unsatisfiable
        );
        assert_eq!(parse_streaming("bytes=-0", 4096), RangeParse::Unsatisfiable);
        assert_eq!(parse_streaming("bytes=0", 4096), RangeParse::Unsatisfiable);

        assert_eq!(parse_streaming("items=0-1", 4096), RangeParse::Ignore);
        assert_eq!(parse_streaming("bytes=0-1,5-9", 4096), RangeParse::Ignore);
    }
}
