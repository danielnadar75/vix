//! Pure, backend-agnostic raw-byte OSC interceptor for terminal & agent buffers.
//!
//! Sits as a tee in front of `alacritty_terminal::Term` so OSC sequences that
//! terminal emulators typically discard (`OSC 9`, `OSC 99`, `OSC 133`, `OSC 777`,
//! `OSC 7501`, as well as `OSC 0/2` titles and `OSC 7` working directory updates)
//! are extracted into strongly-typed events across arbitrary byte-chunk boundaries.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Agent lifecycle / attention state, ordered by attention urgency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AgentState {
    Blocked,
    Error,
    Working,
    Done,
    #[default]
    Idle,
}

impl AgentState {
    /// Sorting rank where lower numbers mean higher attention urgency.
    pub fn sort_rank(self) -> u8 {
        match self {
            Self::Blocked => 0,
            Self::Error => 1,
            Self::Working => 2,
            Self::Done => 3,
            Self::Idle => 4,
        }
    }
}

/// Reason a terminal or agent is requesting user attention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttentionKind {
    Permission,
    Question,
    Auth,
    Notification,
}

/// Progress bar state from `OSC 9;4;<state>[;<pct>]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgressState {
    Clear,
    Normal,
    Error,
    Indeterminate,
    Paused,
}

/// Semantic prompt zone markers from `OSC 133` (FinalTerm / shell integration).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromptZone {
    PromptStart,
    PromptEnd,
    CommandStart,
    CommandEnd { exit_code: Option<i32> },
}

/// Structured agent status payload parsed from `OSC 7501;key=val:key=val`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Osc7501Status {
    pub state: Option<AgentState>,
    pub clear: bool,
    pub id: Option<String>,
    pub kind: Option<AttentionKind>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

/// High-level OSC events intercepted from raw PTY output bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OscEvent {
    Title(String),
    Cwd(PathBuf),
    Notification {
        title: Option<String>,
        body: String,
    },
    Progress {
        state: ProgressState,
        pct: Option<u8>,
    },
    PromptZone(PromptZone),
    AgentStatus(Osc7501Status),
}

/// Decode standard (`+`/`/`) or URL-safe (`-`/`_`) base64 with or without `=` padding
/// into a valid UTF-8 `String`.
///
/// Returns `None` if `input` contains invalid base64 characters, has an invalid
/// length/padding structure, or does not decode to valid UTF-8.
pub fn decode_base64(input: &str) -> Option<String> {
    if input.is_empty() {
        return Some(String::new());
    }

    let bytes = input.as_bytes();
    let pad_count = bytes.iter().rev().take_while(|&&b| b == b'=').count();
    if pad_count > 2 {
        return None;
    }
    if pad_count > 0 && !bytes.len().is_multiple_of(4) {
        return None;
    }

    let data = &bytes[..bytes.len() - pad_count];
    if data.len() % 4 == 1 {
        return None;
    }

    let mut out = Vec::with_capacity((data.len() * 3) / 4);
    let (chunks, rem) = data.as_chunks::<4>();

    for chunk in chunks {
        let a = b64_val(chunk[0])?;
        let b = b64_val(chunk[1])?;
        let c = b64_val(chunk[2])?;
        let d = b64_val(chunk[3])?;
        out.push((a << 2) | (b >> 4));
        out.push((b << 4) | (c >> 2));
        out.push((c << 6) | d);
    }

    match rem.len() {
        0 => {}
        2 => {
            let a = b64_val(rem[0])?;
            let b = b64_val(rem[1])?;
            out.push((a << 2) | (b >> 4));
        }
        3 => {
            let a = b64_val(rem[0])?;
            let b = b64_val(rem[1])?;
            let c = b64_val(rem[2])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        }
        _ => return None,
    }

    String::from_utf8(out).ok()
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

/// Decode base64 if valid printable UTF-8, otherwise preserve raw input.
fn decode_base64_or_raw(val: &str) -> String {
    if let Some(decoded) = decode_base64(val)
        && !decoded
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return decoded;
    }
    val.to_string()
}

/// Percent-decode a URI path segment (e.g. `%20` -> space, UTF-8 byte sequences).
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn join_params(params: &[&[u8]]) -> String {
    let mut out = String::new();
    for (idx, part) in params.iter().enumerate() {
        if idx > 0 {
            out.push(';');
        }
        out.push_str(&String::from_utf8_lossy(part));
    }
    out
}

fn parse_osc7_cwd(raw_uri: &str) -> Option<PathBuf> {
    let rest = raw_uri
        .strip_prefix("file://")
        .or_else(|| raw_uri.strip_prefix("FILE://"))?;
    let slash_idx = rest.find('/')?;
    let raw_path = &rest[slash_idx..];
    if raw_path.is_empty() {
        return None;
    }
    Some(PathBuf::from(percent_decode(raw_path)))
}

fn parse_osc7501(payload: &str) -> Option<Osc7501Status> {
    if payload.trim().is_empty() {
        return None;
    }
    let mut status = Osc7501Status::default();
    let mut any_field = false;

    for pair in payload.split(':') {
        let Some((key, val)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "state" => {
                any_field = true;
                match val.to_ascii_lowercase().as_str() {
                    "idle" => status.state = Some(AgentState::Idle),
                    "working" => status.state = Some(AgentState::Working),
                    "done" => status.state = Some(AgentState::Done),
                    "blocked" => status.state = Some(AgentState::Blocked),
                    "error" => status.state = Some(AgentState::Error),
                    "clear" => status.clear = true,
                    _ => {}
                }
            }
            "id" if !val.is_empty() => {
                any_field = true;
                status.id = Some(val.to_string());
            }
            "kind" => {
                any_field = true;
                match val.to_ascii_lowercase().as_str() {
                    "permission" => status.kind = Some(AttentionKind::Permission),
                    "question" => status.kind = Some(AttentionKind::Question),
                    "auth" => status.kind = Some(AttentionKind::Auth),
                    "notification" => status.kind = Some(AttentionKind::Notification),
                    _ => {}
                }
            }
            "progress" => {
                if let Ok(n) = val.parse::<u16>() {
                    any_field = true;
                    status.progress = Some(n.min(100) as u8);
                }
            }
            "app" if !val.is_empty() => {
                any_field = true;
                status.app = Some(val.to_string());
            }
            "title" if !val.is_empty() => {
                any_field = true;
                status.title = Some(decode_base64_or_raw(val));
            }
            "msg" if !val.is_empty() => {
                any_field = true;
                status.msg = Some(decode_base64_or_raw(val));
            }
            _ => {}
        }
    }

    any_field.then_some(status)
}

/// Stateful raw-byte OSC parser that safely spans arbitrary chunk boundaries.
pub struct OscInterceptor {
    parser: vte::Parser,
}

impl Default for OscInterceptor {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for OscInterceptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OscInterceptor").finish_non_exhaustive()
    }
}

impl OscInterceptor {
    pub fn new() -> Self {
        Self {
            parser: vte::Parser::new(),
        }
    }

    /// Feed raw PTY output bytes into the parser and return any complete OSC events.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<OscEvent> {
        let mut collector = OscCollector { events: Vec::new() };
        self.parser.advance(&mut collector, bytes);
        collector.events
    }
}

struct OscCollector {
    events: Vec<OscEvent>,
}

impl vte::Perform for OscCollector {
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let Some(&code) = params.first() else {
            return;
        };

        match code {
            b"0" | b"2" => {
                if params.len() >= 2 {
                    self.events.push(OscEvent::Title(join_params(&params[1..])));
                }
            }
            b"7" => {
                if params.len() >= 2 {
                    let uri = join_params(&params[1..]);
                    if let Some(path) = parse_osc7_cwd(&uri) {
                        self.events.push(OscEvent::Cwd(path));
                    }
                }
            }
            b"9" => {
                if params.len() >= 2 && params[1] == b"4" {
                    let Some(state_bytes) = params.get(2) else {
                        return;
                    };
                    let state = match *state_bytes {
                        b"0" => ProgressState::Clear,
                        b"1" => ProgressState::Normal,
                        b"2" => ProgressState::Error,
                        b"3" => ProgressState::Indeterminate,
                        b"4" => ProgressState::Paused,
                        _ => return,
                    };
                    let pct = params
                        .get(3)
                        .and_then(|b| std::str::from_utf8(b).ok())
                        .filter(|s| !s.is_empty())
                        .and_then(|s| s.parse::<u16>().ok())
                        .map(|n| n.min(100) as u8);
                    self.events.push(OscEvent::Progress { state, pct });
                } else if params.len() >= 2 {
                    let body = join_params(&params[1..]);
                    self.events
                        .push(OscEvent::Notification { title: None, body });
                }
            }
            b"99" => {
                if params.len() >= 3 {
                    let body = join_params(&params[2..]);
                    self.events
                        .push(OscEvent::Notification { title: None, body });
                }
            }
            b"133" => {
                let Some(marker) = params.get(1) else {
                    return;
                };
                match *marker {
                    b"A" => self
                        .events
                        .push(OscEvent::PromptZone(PromptZone::PromptStart)),
                    b"B" => self
                        .events
                        .push(OscEvent::PromptZone(PromptZone::PromptEnd)),
                    b"C" => self
                        .events
                        .push(OscEvent::PromptZone(PromptZone::CommandStart)),
                    b"D" => {
                        let exit_code = params
                            .get(2)
                            .and_then(|b| std::str::from_utf8(b).ok())
                            .filter(|s| !s.is_empty())
                            .and_then(|s| s.parse::<i32>().ok());
                        self.events
                            .push(OscEvent::PromptZone(PromptZone::CommandEnd { exit_code }));
                    }
                    _ => {}
                }
            }
            b"777" => {
                if params.len() >= 3 && params[1].eq_ignore_ascii_case(b"notify") {
                    let raw_title = String::from_utf8_lossy(params[2]).into_owned();
                    let title = if raw_title.is_empty() {
                        None
                    } else {
                        Some(raw_title)
                    };
                    let body = if params.len() >= 4 {
                        join_params(&params[3..])
                    } else {
                        String::new()
                    };
                    self.events.push(OscEvent::Notification { title, body });
                }
            }
            b"7501" if params.len() >= 2 => {
                let payload = join_params(&params[1..]);
                if let Some(status) = parse_osc7501(&payload) {
                    self.events.push(OscEvent::AgentStatus(status));
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_base64_standard_url_safe_and_unpadded() {
        assert_eq!(decode_base64("SGVsbG8=").as_deref(), Some("Hello"));
        assert_eq!(decode_base64("SGVsbG8").as_deref(), Some("Hello"));
        assert_eq!(
            decode_base64("SGVsbG8sIHdvcmxkIQ==").as_deref(),
            Some("Hello, world!")
        );
        // URL-safe base64 for "?>?" is "Pz4_" (standard is "Pz4/")
        assert_eq!(decode_base64("Pz4_").as_deref(), Some("?>?"));
        assert_eq!(decode_base64("Pz4/").as_deref(), Some("?>?"));
        // Invalid inputs
        assert_eq!(decode_base64("not valid!"), None);
        assert_eq!(decode_base64("A"), None);
        assert_eq!(decode_base64("SGVs==="), None);
    }

    #[test]
    fn osc_0_and_2_titles() {
        let mut osc = OscInterceptor::new();
        let events = osc.feed(b"\x1b]0;Window Title\x07\x1b]2;Pane;Title\x1b\\");
        assert_eq!(
            events,
            vec![
                OscEvent::Title("Window Title".into()),
                OscEvent::Title("Pane;Title".into()),
            ]
        );
    }

    #[test]
    fn osc_7_percent_decoded_cwd() {
        let mut osc = OscInterceptor::new();
        let events = osc.feed(b"\x1b]7;file://myhost.local/Users/dev/my%20project%2Fvix\x07");
        assert_eq!(
            events,
            vec![OscEvent::Cwd(PathBuf::from("/Users/dev/my project/vix"))]
        );

        let events2 = osc.feed(b"\x1b]7;file:///tmp/caf%C3%A9\x1b\\");
        assert_eq!(events2, vec![OscEvent::Cwd(PathBuf::from("/tmp/café"))]);
    }

    #[test]
    fn osc_9_99_777_notifications() {
        let mut osc = OscInterceptor::new();
        let events = osc.feed(
            b"\x1b]9;Build finished\x07\x1b]99;i=1:d=0;Tests passed\x1b\\\x1b]777;notify;Agent;Need approval\x07",
        );
        assert_eq!(
            events,
            vec![
                OscEvent::Notification {
                    title: None,
                    body: "Build finished".into(),
                },
                OscEvent::Notification {
                    title: None,
                    body: "Tests passed".into(),
                },
                OscEvent::Notification {
                    title: Some("Agent".into()),
                    body: "Need approval".into(),
                },
            ]
        );
    }

    #[test]
    fn osc_9_4_progress_states() {
        let mut osc = OscInterceptor::new();
        let events = osc.feed(
            b"\x1b]9;4;0\x07\x1b]9;4;1;42\x07\x1b]9;4;2;150\x07\x1b]9;4;3\x07\x1b]9;4;4;80\x1b\\",
        );
        assert_eq!(
            events,
            vec![
                OscEvent::Progress {
                    state: ProgressState::Clear,
                    pct: None,
                },
                OscEvent::Progress {
                    state: ProgressState::Normal,
                    pct: Some(42),
                },
                OscEvent::Progress {
                    state: ProgressState::Error,
                    pct: Some(100),
                },
                OscEvent::Progress {
                    state: ProgressState::Indeterminate,
                    pct: None,
                },
                OscEvent::Progress {
                    state: ProgressState::Paused,
                    pct: Some(80),
                },
            ]
        );
    }

    #[test]
    fn osc_133_prompt_zones_and_exit_codes() {
        let mut osc = OscInterceptor::new();
        let events =
            osc.feed(b"\x1b]133;A\x07\x1b]133;B\x07\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;D;127\x07\x1b]133;D\x07");
        assert_eq!(
            events,
            vec![
                OscEvent::PromptZone(PromptZone::PromptStart),
                OscEvent::PromptZone(PromptZone::PromptEnd),
                OscEvent::PromptZone(PromptZone::CommandStart),
                OscEvent::PromptZone(PromptZone::CommandEnd { exit_code: Some(0) }),
                OscEvent::PromptZone(PromptZone::CommandEnd {
                    exit_code: Some(127)
                }),
                OscEvent::PromptZone(PromptZone::CommandEnd { exit_code: None }),
            ]
        );
    }

    #[test]
    fn osc_7501_all_fields_states_kinds_and_fallback() {
        let mut osc = OscInterceptor::new();
        // Base64: "QWdlbnQgUmVhZHk=" -> "Agent Ready", "QWxsb3cgY29tbWFuZD8" -> "Allow command?"
        let events = osc.feed(
            b"\x1b]7501;state=blocked:id=sess-1:kind=permission:progress=75:app=claude:title=QWdlbnQgUmVhZHk=:msg=QWxsb3cgY29tbWFuZD8\x07",
        );
        assert_eq!(
            events,
            vec![OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Blocked),
                clear: false,
                id: Some("sess-1".into()),
                kind: Some(AttentionKind::Permission),
                progress: Some(75),
                app: Some("claude".into()),
                title: Some("Agent Ready".into()),
                msg: Some("Allow command?".into()),
            })]
        );

        // Test all remaining states, kinds, progress clamping, and raw fallback for non-base64
        let events2 = osc.feed(
            b"\x1b]7501;state=working:kind=question:progress=120:msg=raw message!\x07\
              \x1b]7501;state=error:kind=auth:title=Auth Failed\x07\
              \x1b]7501;state=done\x07\
              \x1b]7501;state=idle\x07\
              \x1b]7501;state=clear\x07",
        );
        assert_eq!(events2.len(), 5);
        assert_eq!(
            events2[0],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Working),
                kind: Some(AttentionKind::Question),
                progress: Some(100),
                msg: Some("raw message!".into()),
                ..Default::default()
            })
        );
        assert_eq!(
            events2[1],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Error),
                kind: Some(AttentionKind::Auth),
                title: Some("Auth Failed".into()),
                ..Default::default()
            })
        );
        assert_eq!(
            events2[2],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Done),
                ..Default::default()
            })
        );
        assert_eq!(
            events2[3],
            OscEvent::AgentStatus(Osc7501Status {
                state: Some(AgentState::Idle),
                ..Default::default()
            })
        );
        assert_eq!(
            events2[4],
            OscEvent::AgentStatus(Osc7501Status {
                clear: true,
                ..Default::default()
            })
        );
    }

    #[test]
    fn osc_split_across_arbitrary_byte_chunks() {
        let payload = b"prefix\x1b]7501;state=working:progress=50:msg=SGVsbG8=\x1b\\middle\x1b]2;Split Title\x07suffix";
        let mut osc = OscInterceptor::new();
        let mut collected = Vec::new();
        // Feed 1 byte at a time to stress every boundary
        for byte in payload {
            collected.extend(osc.feed(&[*byte]));
        }
        assert_eq!(
            collected,
            vec![
                OscEvent::AgentStatus(Osc7501Status {
                    state: Some(AgentState::Working),
                    progress: Some(50),
                    msg: Some("Hello".into()),
                    ..Default::default()
                }),
                OscEvent::Title("Split Title".into()),
            ]
        );
    }

    #[test]
    fn agent_state_sort_rank_orders_by_urgency() {
        let mut states = [
            AgentState::Idle,
            AgentState::Done,
            AgentState::Working,
            AgentState::Error,
            AgentState::Blocked,
        ];
        states.sort_by_key(|s| s.sort_rank());
        assert_eq!(
            states,
            [
                AgentState::Blocked,
                AgentState::Error,
                AgentState::Working,
                AgentState::Done,
                AgentState::Idle,
            ]
        );
        assert_eq!(AgentState::Blocked.sort_rank(), 0);
        assert_eq!(AgentState::Error.sort_rank(), 1);
        assert_eq!(AgentState::Working.sort_rank(), 2);
        assert_eq!(AgentState::Done.sort_rank(), 3);
        assert_eq!(AgentState::Idle.sort_rank(), 4);
    }
}
