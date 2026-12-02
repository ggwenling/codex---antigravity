use chrono::{DateTime, Utc};
use serde::{de::IgnoredAny, Deserialize, Serialize};
use std::io::{self, BufRead, Read};

const PREFIX_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Tokens {
    #[serde(rename = "input_tokens")]
    pub input: u64,
    #[serde(rename = "cached_input_tokens", default)]
    pub cached: u64,
    #[serde(rename = "cache_write_input_tokens", default)]
    pub cache_write: u64,
    #[serde(rename = "output_tokens")]
    pub output: u64,
    #[serde(rename = "reasoning_output_tokens", default)]
    pub reasoning: u64,
    #[serde(rename = "total_tokens")]
    pub total: u64,
}

impl Tokens {
    fn valid(self) -> bool {
        self.cached <= self.input
            && self.cache_write <= self.input - self.cached
            && self.reasoning <= self.output
            && self.input.checked_add(self.output) == Some(self.total)
    }

    /// Vendor sent a total with every exclusive/inclusive component at zero.
    pub(crate) fn is_total_only(self) -> bool {
        self.total > 0
            && self.input == 0
            && self.cached == 0
            && self.cache_write == 0
            && self.output == 0
            && self.reasoning == 0
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RateLimitWindow {
    pub used_percent: f64,
    #[serde(default, alias = "window_duration_mins")]
    pub window_minutes: Option<i64>,
    #[serde(default)]
    pub resets_at: Option<i64>,
    #[serde(default)]
    pub resets_in_seconds: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct RateLimitSnapshot {
    #[serde(default)]
    pub limit_id: Option<String>,
    #[serde(default)]
    pub plan_type: Option<String>,
    #[serde(default)]
    pub primary: Option<RateLimitWindow>,
    #[serde(default)]
    pub secondary: Option<RateLimitWindow>,
}

pub(crate) struct Event {
    pub at: DateTime<Utc>,
    pub kind: Kind,
    pub rate_limits: Option<RateLimitSnapshot>,
    /// The token payload was rejected. Callers must not invent a breakdown.
    pub reject_tokens: bool,
}

pub(crate) enum Kind {
    Session {
        session_id: Option<String>,
        thread_id: Option<String>,
        parent_thread: Option<String>,
        inherited: bool,
        workspace: Option<String>,
    },
    TurnContext {
        turn_id: Option<String>,
        model: Option<String>,
    },
    StartTurn(Option<String>),
    EndTurn,
    RequestBoundary,
    Modern {
        session_id: Option<String>,
        thread_id: Option<String>,
        turn_id: Option<String>,
        response_id: String,
        usage: Tokens,
        total: Option<Tokens>,
        compaction: bool,
    },
    Legacy {
        total: Tokens,
        last: Option<Tokens>,
    },
    /// A vendor total with no component breakdown. Not fed into legacy deltas.
    TotalOnly {
        total: u64,
        session_id: Option<String>,
        thread_id: Option<String>,
    },
    RejectedTokens,
}

#[derive(Default)]
pub(crate) struct Scan {
    pub bytes: u64,
    pub partial: bool,
    pub pending: bool,
}

#[derive(Debug)]
pub(crate) enum ScanError {
    Io(io::Error),
    Sql(rusqlite::Error),
}

// Limit each JSON deserializer to one physical line without allocating the line.
struct Line<'a, R> {
    source: &'a mut R,
    bytes: u64,
    ended: bool,
}

impl<R: BufRead> Read for Line<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.ended || output.is_empty() {
            return Ok(0);
        }
        let buffer = self.source.fill_buf()?;
        let window = &buffer[..buffer.len().min(output.len())];
        let end = window.iter().position(|&byte| byte == b'\n');
        let content = end.unwrap_or(window.len());
        output[..content].copy_from_slice(&window[..content]);
        let consumed = content + usize::from(end.is_some());
        self.source.consume(consumed);
        self.bytes += consumed as u64;
        self.ended = end.is_some();
        Ok(content)
    }
}

pub(crate) fn scan<R: BufRead>(
    mut reader: R,
    sealed: bool,
    mut on_event: impl FnMut(Event) -> Result<(), rusqlite::Error>,
) -> Result<Scan, ScanError> {
    let mut result = Scan::default();
    let mut prefix = vec![0; PREFIX_BYTES];
    loop {
        let mut line = Line {
            source: &mut reader,
            bytes: 0,
            ended: false,
        };
        let mut size = 0;
        while size < prefix.len() {
            let count = line.read(&mut prefix[size..]).map_err(ScanError::Io)?;
            if count == 0 {
                break;
            }
            size += count;
        }
        if line.bytes == 0 {
            return Ok(result);
        }
        let bytes = &prefix[..size];
        let parsed = if size < prefix.len() {
            parse_complete(bytes)
        } else {
            parse_long(bytes, &mut line)?
        };
        if !line.ended && !sealed {
            result.pending = true;
            return Ok(result);
        }
        result.bytes += line.bytes;
        match parsed {
            Ok(Some(event)) => {
                if event.reject_tokens {
                    result.partial = true;
                }
                on_event(event).map_err(ScanError::Sql)?;
            }
            Ok(None) => {}
            Err(()) => result.partial = true,
        }
        if !line.ended {
            return Ok(result);
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecordType {
    SessionMeta,
    TurnContext,
    TokenUsageRecord,
    EventMsg,
    ResponseItem,
    Compacted,
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Envelope<T> {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: RecordType,
    payload: Option<T>,
}

#[derive(Deserialize)]
struct Session {
    session_id: Option<String>,
    id: Option<String>,
    forked_from_id: Option<String>,
    history_base: Option<HistoryBase>,
    subagent_history_start_ordinal: Option<u64>,
    source: Option<SessionSource>,
    #[serde(default)]
    cwd: Option<String>,
}

#[derive(Deserialize)]
struct HistoryBase {
    thread_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SessionSource {
    Subagent(SubagentSource),
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum SubagentSource {
    ThreadSpawn {
        parent_thread_id: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct TurnContext {
    turn_id: Option<String>,
    model: Option<String>,
}

#[derive(Deserialize)]
struct Record {
    session_id: Option<String>,
    thread_id: Option<String>,
    turn_id: Option<String>,
    response_id: String,
    usage: Tokens,
    thread_token_usage: Option<Tokens>,
}

impl Record {
    fn into_kind(self, compaction: bool) -> Result<Kind, ()> {
        if self.response_id.is_empty() {
            return Err(());
        }
        if self.usage.is_total_only() {
            return Ok(Kind::TotalOnly {
                total: self.usage.total,
                session_id: self.session_id,
                thread_id: self.thread_id,
            });
        }
        if !self.usage.valid() {
            return Err(());
        }
        Ok(Kind::Modern {
            session_id: self.session_id,
            thread_id: self.thread_id,
            turn_id: self.turn_id,
            response_id: self.response_id,
            usage: self.usage,
            total: self.thread_token_usage.filter(|tokens| tokens.valid()),
            compaction,
        })
    }
}

#[derive(Deserialize)]
struct Compacted {
    compaction_response_id: Option<String>,
    latest_token_usage_record: Option<Record>,
}

impl Compacted {
    fn into_kind(self) -> Result<Option<Kind>, ()> {
        match (self.compaction_response_id, self.latest_token_usage_record) {
            (Some(id), Some(record)) if id == record.response_id => {
                record.into_kind(true).map(Some)
            }
            (Some(_), Some(_)) => Err(()),
            // Restored snapshots may contain the most recent request without a new compaction.
            _ => Ok(None),
        }
    }
}

#[derive(Deserialize)]
struct EventMessage {
    #[serde(rename = "type")]
    kind: String,
    turn_id: Option<String>,
    info: Option<Count>,
    #[serde(default)]
    rate_limits: Option<RateLimitSnapshot>,
}

#[derive(Deserialize)]
struct Count {
    total_token_usage: Tokens,
    last_token_usage: Option<Tokens>,
}

impl Count {
    fn into_kind(self) -> Result<Option<Kind>, ()> {
        if self.total_token_usage.is_total_only() {
            return Ok(Some(Kind::TotalOnly {
                total: self.total_token_usage.total,
                session_id: None,
                thread_id: None,
            }));
        }
        if !self.total_token_usage.valid() {
            return Err(());
        }
        let last = match self.last_token_usage {
            // Replay/context checkpoints can carry a total-only size without an API call.
            Some(Tokens {
                input: 0,
                cached: 0,
                cache_write: 0,
                output: 0,
                reasoning: 0,
                ..
            }) => Some(Tokens::default()),
            Some(tokens) if !tokens.valid() => return Err(()),
            last => last,
        };
        Ok(Some(Kind::Legacy {
            total: self.total_token_usage,
            last,
        }))
    }
}

#[derive(Deserialize)]
struct ResponseItem {
    #[serde(rename = "type")]
    kind: String,
    role: Option<String>,
}

fn parse_complete(bytes: &[u8]) -> Result<Option<Event>, ()> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let kind = prefix_type(bytes).ok_or(())?;
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let parsed = decode(kind, &mut de).map_err(|_| ())?;
    if !matches!(kind, RecordType::Other) {
        de.end().map_err(|_| ())?;
    }
    parsed
}

fn decode<'de, D: serde::Deserializer<'de>>(
    kind: RecordType,
    de: D,
) -> Result<Result<Option<Event>, ()>, D::Error> {
    match kind {
        RecordType::SessionMeta => Envelope::<Session>::deserialize(de).map(|wire| {
            event(wire, |session| {
                let history = session.history_base.is_some();
                let parent_thread = session
                    .forked_from_id
                    .or_else(|| session.history_base.and_then(|history| history.thread_id))
                    .or(match session.source {
                        Some(SessionSource::Subagent(SubagentSource::ThreadSpawn {
                            parent_thread_id,
                        })) => Some(parent_thread_id),
                        _ => None,
                    });
                let inherited = parent_thread.is_some()
                    || history
                    || session.subagent_history_start_ordinal.unwrap_or(0) > 0;
                Ok(Some(Kind::Session {
                    session_id: session.session_id,
                    thread_id: session.id,
                    parent_thread,
                    inherited,
                    workspace: session.cwd,
                }))
            })
        }),
        RecordType::TurnContext => Envelope::<TurnContext>::deserialize(de).map(|wire| {
            event(wire, |context| {
                Ok(Some(Kind::TurnContext {
                    turn_id: context.turn_id,
                    model: context.model,
                }))
            })
        }),
        RecordType::TokenUsageRecord => Envelope::<Record>::deserialize(de)
            .map(|wire| event(wire, |record| record.into_kind(false).map(Some))),
        RecordType::Compacted => {
            Envelope::<Compacted>::deserialize(de).map(|wire| event(wire, Compacted::into_kind))
        }
        RecordType::EventMsg => Envelope::<EventMessage>::deserialize(de).map(|wire| {
            let timestamp = wire.timestamp.clone();
            let limits = wire
                .payload
                .as_ref()
                .and_then(|payload| payload.rate_limits.clone());
            let parsed = event(wire, |message| match message.kind.as_str() {
                "task_started" | "turn_started" => Ok(Some(Kind::StartTurn(message.turn_id))),
                "task_complete" | "turn_completed" | "turn_aborted" => Ok(Some(Kind::EndTurn)),
                "user_message" => Ok(Some(Kind::RequestBoundary)),
                "token_count" => match message.info {
                    Some(count) => match count.into_kind() {
                        Ok(kind) => Ok(kind),
                        Err(()) => Ok(Some(Kind::RejectedTokens)),
                    },
                    None => Ok(None),
                },
                _ => Ok(None),
            });
            attach_rate_limits(parsed, limits, timestamp)
        }),
        RecordType::ResponseItem => Envelope::<ResponseItem>::deserialize(de).map(|wire| {
            event(wire, |item| {
                Ok(match (item.kind.as_str(), item.role.as_deref()) {
                    ("message", Some("user"))
                    | ("function_call_output", _)
                    | ("custom_tool_call_output", _) => Some(Kind::RequestBoundary),
                    _ => None,
                })
            })
        }),
        RecordType::Other => Ok(Ok(None)),
    }
}

fn event<T>(
    wire: Envelope<T>,
    kind: impl FnOnce(T) -> Result<Option<Kind>, ()>,
) -> Result<Option<Event>, ()> {
    let Some(kind) = kind(wire.payload.ok_or(())?)? else {
        return Ok(None);
    };
    Ok(Some(Event {
        at: DateTime::parse_from_rfc3339(&wire.timestamp.ok_or(())?)
            .map_err(|_| ())?
            .with_timezone(&Utc),
        kind,
        rate_limits: None,
        reject_tokens: false,
    }))
}

fn attach_rate_limits(
    parsed: Result<Option<Event>, ()>,
    limits: Option<RateLimitSnapshot>,
    timestamp: Option<String>,
) -> Result<Option<Event>, ()> {
    match parsed {
        Ok(Some(mut event)) => {
            if matches!(event.kind, Kind::RejectedTokens) {
                event.reject_tokens = true;
            }
            event.rate_limits = limits;
            Ok(Some(event))
        }
        Ok(None) if limits.is_some() => Ok(Some(Event {
            at: parse_timestamp(timestamp)?,
            kind: Kind::RejectedTokens,
            rate_limits: limits,
            reject_tokens: false,
        })),
        Err(()) if limits.is_some() => Ok(Some(Event {
            at: parse_timestamp(timestamp)?,
            kind: Kind::RejectedTokens,
            rate_limits: limits,
            reject_tokens: true,
        })),
        other => other,
    }
}

fn parse_timestamp(timestamp: Option<String>) -> Result<DateTime<Utc>, ()> {
    Ok(DateTime::parse_from_rfc3339(&timestamp.ok_or(())?)
        .map_err(|_| ())?
        .with_timezone(&Utc))
}

// Find the native envelope header without trying to deserialize its large payload.
fn prefix_type(bytes: &[u8]) -> Option<RecordType> {
    use serde::de::{DeserializeSeed, MapAccess, Visitor};
    struct Header<'a>(&'a mut Option<RecordType>);
    impl<'de> DeserializeSeed<'de> for Header<'_> {
        type Value = ();

        fn deserialize<D: serde::Deserializer<'de>>(self, de: D) -> Result<(), D::Error> {
            de.deserialize_map(self)
        }
    }
    impl<'de> Visitor<'de> for Header<'_> {
        type Value = ();

        fn expecting(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            output.write_str("a rollout envelope")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
            while let Some(key) = map.next_key::<std::borrow::Cow<'de, str>>()? {
                if key == "type" {
                    *self.0 = Some(map.next_value()?);
                    break;
                }
                map.next_value::<IgnoredAny>()?;
            }
            Ok(())
        }
    }
    let mut kind = None;
    let _ = Header(&mut kind).deserialize(&mut serde_json::Deserializer::from_slice(bytes));
    kind
}

fn parse_long<R: BufRead>(
    prefix: &[u8],
    line: &mut Line<'_, R>,
) -> Result<Result<Option<Event>, ()>, ScanError> {
    let parsed = match prefix_type(prefix) {
        Some(RecordType::Other) => Ok(None),
        kind => {
            let mut source = LimitedMetadata::new(prefix.chain(&mut *line));
            let mut de = serde_json::Deserializer::from_reader(io::BufReader::new(&mut source));
            let parsed = match kind {
                Some(kind) => decode(kind, &mut de),
                None => Envelope::<Compacted>::deserialize(&mut de).map(|wire| {
                    // A reformatted compaction can put its large payload before "type".
                    match wire.kind {
                        RecordType::Compacted => event(wire, Compacted::into_kind),
                        RecordType::Other => Ok(None),
                        _ => Err(()),
                    }
                }),
            };
            match parsed.and_then(|event| de.end().map(|()| event)) {
                Ok(event) => event,
                Err(_) if source.exceeded => Err(()),
                Err(error) if error.is_io() => return Err(ScanError::Io(error.into())),
                Err(_) => Err(()),
            }
        }
    };
    io::copy(line, &mut io::sink()).map_err(ScanError::Io)?;
    Ok(parsed)
}

// The streaming JSON reader can skip large ignored values, but its key and
// selected string scratch buffers normally grow with input. Bound those
// fields and the nesting depth while leaving ignored transcript text intact.
struct LimitedMetadata<R> {
    reader: R,
    containers: [u8; 128],
    depth: usize,
    next_key: bool,
    string: bool,
    escaped: bool,
    key: [u8; 256],
    key_len: Option<usize>,
    key_escaped: bool,
    protect_value: bool,
    remaining: Option<usize>,
    exceeded: bool,
}

impl<R: Read> LimitedMetadata<R> {
    fn new(reader: R) -> Self {
        Self {
            reader,
            containers: [0; 128],
            depth: 0,
            next_key: false,
            string: false,
            escaped: false,
            key: [0; 256],
            key_len: None,
            key_escaped: false,
            protect_value: false,
            remaining: None,
            exceeded: false,
        }
    }

    fn check(&mut self, byte: u8) -> Option<()> {
        if self.string {
            if byte == b'"' && !self.escaped {
                self.string = false;
                self.remaining = None;
                if let Some(len) = self.key_len.take() {
                    self.protect_value = self.key_escaped
                        || matches!(
                            &self.key[..len],
                            b"type"
                                | b"role"
                                | b"timestamp"
                                | b"id"
                                | b"model"
                                | b"session_id"
                                | b"thread_id"
                                | b"turn_id"
                                | b"response_id"
                                | b"compaction_response_id"
                                | b"forked_from_id"
                                | b"parent_thread_id"
                                | b"source"
                        );
                }
            } else {
                if let Some(remaining) = &mut self.remaining {
                    *remaining = remaining.checked_sub(1)?;
                }
                if let Some(len) = &mut self.key_len {
                    self.key[*len] = byte;
                    *len += 1;
                    self.key_escaped |= byte == b'\\';
                }
                self.escaped = byte == b'\\' && !self.escaped;
            }
            return Some(());
        }

        match byte {
            b'"' => {
                self.string = true;
                self.key_len = self.next_key.then_some(0);
                self.key_escaped = false;
                self.remaining = if self.next_key {
                    Some(self.key.len())
                } else {
                    self.protect_value.then_some(1024)
                };
                self.protect_value = false;
                self.next_key = false;
            }
            b'{' | b'[' => {
                *self.containers.get_mut(self.depth)? = byte;
                self.depth += 1;
                self.next_key = byte == b'{';
                self.protect_value = false;
            }
            b'}' | b']' => {
                self.depth = self.depth.checked_sub(1)?;
                self.next_key = false;
                self.protect_value = false;
            }
            b',' => {
                self.next_key = self.depth > 0 && self.containers[self.depth - 1] == b'{';
                self.protect_value = false;
            }
            b':' => self.next_key = false,
            byte if byte.is_ascii_whitespace() => {}
            _ => {
                self.next_key = false;
                self.protect_value = false;
            }
        }
        Some(())
    }
}

impl<R: Read> Read for LimitedMetadata<R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(output)?;
        for &byte in &output[..count] {
            if self.check(byte).is_none() {
                self.exceeded = true;
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "rollout metadata limit exceeded",
                ));
            }
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_compaction_keeps_selected_usage_with_payload_first() {
        let body = "a\\\"b".repeat(PREFIX_BYTES);
        let transcript = serde_json::to_string(&body).unwrap();
        let line = format!(
            r#"{{"payload":{{"replacement_history":[{{"content":{transcript}}}],
                "compaction_response_id":"response","latest_token_usage_record":{{
                    "response_id":"response","usage":{{"input_tokens":10,"output_tokens":2,"total_tokens":12}}
                }}}},"timestamp":"2026-11-26T16:00:00Z","type":"compacted"}}"#
        ).replace('\n', "");
        let mut usage = None;
        let report = scan(line.as_bytes(), true, |event| {
            if let Kind::Modern {
                usage: tokens,
                compaction: true,
                ..
            } = event.kind
            {
                usage = Some(tokens);
            }
            Ok(())
        })
        .unwrap();
        assert!(!report.partial && !report.pending);
        assert_eq!(report.bytes, line.len() as u64);
        assert_eq!(usage.unwrap().total, 12);
    }

    #[test]
    fn live_tail_sets_pending_without_committing_it() {
        let first = br#"{"timestamp":"2026-11-26T16:00:00Z","type":"turn_context","payload":{"model":"gpt-6.2-sol"}}"#;
        let second = br#"{"type":"token_usage_record","payload":"#;
        let input = [first.as_slice(), b"\n", second.as_slice()].concat();
        let mut events = 0;
        let report = scan(input.as_slice(), false, |_| {
            events += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(events, 1);
        assert_eq!(report.bytes, first.len() as u64 + 1);
        assert!(!report.partial && report.pending);
    }

    #[test]
    fn excessive_metadata_marks_partial_and_allows_next_row() {
        let malformed = format!(
            r#"{{"type":"compacted","timestamp":"{}"}}"#,
            "x".repeat(PREFIX_BYTES * 2)
        );
        let line = br#"{"timestamp":"2026-11-26T16:00:00Z","type":"session_meta","payload":{"id":"session","source":{"subagent":{"thread_spawn":{"parent_thread_id":"parent"}}}}}"#;
        let input = [malformed.as_bytes(), b"\n", line.as_slice(), b"\n"].concat();
        let mut parent = None;
        let report = scan(input.as_slice(), false, |event| {
            if let Kind::Session {
                parent_thread,
                inherited: true,
                ..
            } = event.kind
            {
                parent = parent_thread;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(report.bytes, input.len() as u64);
        assert!(report.partial && !report.pending);
        assert_eq!(parent.as_deref(), Some("parent"));
    }

    #[test]
    fn token_count_keeps_rate_limits_and_total_only_usage() {
        let line = concat!(
            r#"{"timestamp":"2026-11-27T01:02:03Z","type":"event_msg","payload":{"type":"token_count","#,
            r#""info":{"total_token_usage":{"input_tokens":0,"output_tokens":0,"total_tokens":80}},"#,
            r#""rate_limits":{"limit_id":"codex","plan_type":"plus","primary":{"used_percent":12.5,"window_minutes":300,"resets_at":1790000000},"secondary":{"used_percent":40,"window_duration_mins":10080,"resets_at":1790500000}}}}"#,
            "\n"
        );
        let mut seen = None;
        let report = scan(line.as_bytes(), true, |event| {
            seen = Some((
                matches!(event.kind, Kind::TotalOnly { total: 80, .. }),
                event.rate_limits.as_ref().map(|limits| {
                    (
                        limits.plan_type.clone(),
                        limits.primary.as_ref().map(|window| window.window_minutes),
                        limits
                            .secondary
                            .as_ref()
                            .map(|window| window.window_minutes),
                    )
                }),
            ));
            Ok(())
        })
        .unwrap();
        assert!(!report.partial && !report.pending);
        assert_eq!(
            seen,
            Some((
                true,
                Some((Some("plus".to_owned()), Some(Some(300)), Some(Some(10080))))
            ))
        );
    }
}
