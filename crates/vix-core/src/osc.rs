//! Pure, backend-agnostic raw-byte OSC interceptor for terminal & agent buffers.
//!
//! Sits as a tee in front of `alacritty_terminal::Term` so OSC sequences that
//! terminal emulators typically discard (`OSC 9`, `OSC 99`, `OSC 133`, `OSC 777`,
//! `OSC 7501`, `OSC 7577`, as well as `OSC 0/2` titles and `OSC 7` working
//! directory updates) are extracted into strongly-typed events across arbitrary
//! byte-chunk boundaries.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Maximum number of concurrent unfinished multi-part Kitty `OSC 99` notifications tracked.
pub const MAX_PENDING_OSC99: usize = 16;

/// Maximum buffered bytes (title + body combined) retained per Kitty `OSC 99` notification.
pub const MAX_OSC99_BYTES: usize = 4096;

/// Maximum byte length accepted for an `OSC 7577` program resume payload before parsing/MAC check.
pub const MAX_OSC7577_BYTES: usize = 8192;

/// Maximum byte length retained for a Kitty `OSC 99` notification ID (`i=<id>`).
const MAX_OSC99_ID_BYTES: usize = 128;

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

    /// Human-readable status label used for sidebar display and filtering.
    pub fn label(self) -> &'static str {
        match self {
            Self::Blocked => "Blocked",
            Self::Error => "Error",
            Self::Working => "Working",
            Self::Done => "Done",
            Self::Idle => "Idle",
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

/// Authenticated program resume payload parsed from `OSC 7577;<body...>:mac=<sha256-hex>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Osc7577Payload {
    pub raw_body: String,
    pub mac: String,
    pub pid: Option<u32>,
    pub time: u64,
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub clear: bool,
    pub app: Option<String>,
    pub session_id: Option<String>,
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
    Resume(Osc7577Payload),
}

const B64_ENCODE_TABLE: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode raw bytes as standard padded base64 (`+`/`/` with `=` padding).
pub fn encode_base64(input: &[u8]) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, rem) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = ((chunk[0] as u32) << 16) | ((chunk[1] as u32) << 8) | (chunk[2] as u32);
        out.push(B64_ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(B64_ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(B64_ENCODE_TABLE[((n >> 6) & 0x3f) as usize] as char);
        out.push(B64_ENCODE_TABLE[(n & 0x3f) as usize] as char);
    }
    match rem {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(B64_ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(B64_ENCODE_TABLE[((n >> 18) & 0x3f) as usize] as char);
            out.push(B64_ENCODE_TABLE[((n >> 12) & 0x3f) as usize] as char);
            out.push(B64_ENCODE_TABLE[((n >> 6) & 0x3f) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

/// Compute FIPS 180-4 SHA-256 digest in pure Rust (zero external dependencies, zero `unsafe`).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let pad_len = (56usize.wrapping_sub((data.len() + 1) % 64)) % 64;
    let mut padded = Vec::with_capacity(data.len() + 1 + pad_len + 8);
    padded.extend_from_slice(data);
    padded.push(0x80);
    padded.resize(padded.len() + pad_len, 0);
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let (blocks, _) = padded.as_chunks::<64>();
    for block in blocks {
        let mut w = [0u32; 64];
        let (words, _) = block.as_chunks::<4>();
        for (i, word) in words.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        let vars = [a, b, c, d, e, f, g, hh];
        for (slot, val) in h.iter_mut().zip(vars) {
            *slot = slot.wrapping_add(val);
        }
    }

    let mut out = [0u8; 32];
    for (chunk, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(h) {
        *chunk = word.to_be_bytes();
    }
    out
}

/// Encode raw bytes as lowercase hexadecimal.
pub(crate) fn hex_encode_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Compute lowercase 64-character SHA-256 hex digest.
pub fn sha256_hex(data: &[u8]) -> String {
    hex_encode_lower(&sha256(data))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn compute_osc7577_mac(raw_body: &str, token: &str) -> String {
    let mut msg = Vec::with_capacity(raw_body.len() + 1 + token.len());
    msg.extend_from_slice(raw_body.as_bytes());
    msg.push(b':');
    msg.extend_from_slice(token.as_bytes());
    sha256_hex(&msg)
}

/// Verify an `OSC 7577` MAC (`SHA256("<raw_body>:" + token)`) in constant time.
pub fn verify_osc7577_mac(raw_body: &str, expected_mac_hex: &str, token: &str) -> bool {
    if token.is_empty() || expected_mac_hex.len() != 64 {
        return false;
    }
    let computed = compute_osc7577_mac(raw_body, token);
    constant_time_eq(computed.as_bytes(), expected_mac_hex.as_bytes())
}

/// Decode standard (`+`/`/`) or URL-safe (`-`/`_`) base64 with or without `=` padding
/// into raw bytes.
///
/// Returns `None` if `bytes` contains invalid base64 characters or has an invalid
/// length/padding structure.
fn decode_base64_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.is_empty() {
        return Some(Vec::new());
    }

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

    Some(out)
}

/// Decode standard (`+`/`/`) or URL-safe (`-`/`_`) base64 with or without `=` padding
/// into a valid UTF-8 `String`.
///
/// Returns `None` if `input` contains invalid base64 characters, has an invalid
/// length/padding structure, or does not decode to valid UTF-8.
pub fn decode_base64(input: &str) -> Option<String> {
    let bytes = decode_base64_bytes(input.as_bytes())?;
    String::from_utf8(bytes).ok()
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

fn sanitize_osc_token_value(val: &str) -> String {
    val.chars()
        .filter(|&c| !c.is_control() && c != ':' && c != ';' && c != '=')
        .collect()
}

fn sanitize_osc_text_value(val: &str) -> String {
    val.chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect()
}

/// Encode an `OSC 7501` structured agent status sequence (`ESC ] 7501 ; ... ST`).
///
/// Sanitizes control characters and delimiters (`:`, `;`, `=`) on plain token fields
/// and base64-encodes `title` and `msg` so output round-trips cleanly through `OscInterceptor`.
/// Returns an empty string when `status` has no encodable fields.
pub fn encode_osc7501(status: &Osc7501Status) -> String {
    let mut parts: Vec<String> = Vec::new();
    if status.clear {
        parts.push("state=clear".to_string());
    } else if let Some(state) = status.state {
        let s = match state {
            AgentState::Idle => "idle",
            AgentState::Working => "working",
            AgentState::Done => "done",
            AgentState::Blocked => "blocked",
            AgentState::Error => "error",
        };
        parts.push(format!("state={s}"));
    }
    if let Some(id) = status
        .id
        .as_deref()
        .map(sanitize_osc_token_value)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("id={id}"));
    }
    if let Some(kind) = status.kind {
        let k = match kind {
            AttentionKind::Permission => "permission",
            AttentionKind::Question => "question",
            AttentionKind::Auth => "auth",
            AttentionKind::Notification => "notification",
        };
        parts.push(format!("kind={k}"));
    }
    if let Some(progress) = status.progress {
        parts.push(format!("progress={}", progress.min(100)));
    }
    if let Some(app) = status
        .app
        .as_deref()
        .map(sanitize_osc_token_value)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("app={app}"));
    }
    if let Some(title) = status
        .title
        .as_deref()
        .map(sanitize_osc_text_value)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("title={}", encode_base64(title.as_bytes())));
    }
    if let Some(msg) = status
        .msg
        .as_deref()
        .map(sanitize_osc_text_value)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("msg={}", encode_base64(msg.as_bytes())));
    }

    if parts.is_empty() {
        return String::new();
    }
    format!("\x1b]7501;{}\x1b\\", parts.join(":"))
}

fn parse_osc7577(payload: &str) -> Option<Osc7577Payload> {
    if payload.len() > MAX_OSC7577_BYTES {
        return None;
    }
    let (raw_body, mac) = payload.rsplit_once(":mac=")?;
    if raw_body.is_empty()
        || mac.len() != 64
        || !mac.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }

    let mut pid: Option<u32> = None;
    let mut time: Option<u64> = None;
    let mut argv: Vec<String> = Vec::new();
    let mut cwd: Option<PathBuf> = None;
    let mut clear = false;
    let mut app: Option<String> = None;
    let mut session_id: Option<String> = None;

    for pair in raw_body.split(':') {
        let Some((key, val)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "mac" => return None,
            "pid" => {
                pid = Some(val.parse::<u32>().ok()?);
            }
            "time" => {
                time = Some(val.parse::<u64>().ok()?);
            }
            "argv" => {
                argv.clear();
                if !val.is_empty() {
                    for part in val.split(',') {
                        let decoded = decode_base64(part)?;
                        if decoded.contains('\0') {
                            return None;
                        }
                        argv.push(decoded);
                    }
                }
            }
            "cwd" => {
                if !val.is_empty() {
                    let decoded = decode_base64(val)?;
                    if decoded.is_empty() || decoded.contains('\0') {
                        return None;
                    }
                    cwd = Some(PathBuf::from(decoded));
                }
            }
            "clear" => match val {
                "1" => clear = true,
                "0" => clear = false,
                _ => return None,
            },
            "app" if !val.is_empty() => {
                if val.chars().any(char::is_control) {
                    return None;
                }
                app = Some(val.to_string());
            }
            "session" if !val.is_empty() => {
                if val.chars().any(char::is_control) {
                    return None;
                }
                session_id = Some(val.to_string());
            }
            _ => {}
        }
    }

    let time = time?;
    Some(Osc7577Payload {
        raw_body: raw_body.to_string(),
        mac: mac.to_string(),
        pid,
        time,
        argv,
        cwd,
        clear,
        app,
        session_id,
    })
}

/// Encode a signed `OSC 7577` program resume sequence (`ESC ] 7577 ; ... : mac=<sha256> ST`).
///
/// Rejects empty tokens, tokens containing control characters, empty `argv` / empty `argv[0]`,
/// NUL bytes in `argv`, and control characters in `cwd` (returning an empty string).
/// Sanitizes `app` and `session_id` to strip control characters and delimiters.
pub fn encode_osc7577(
    pid: u32,
    time: u64,
    argv: &[&str],
    cwd: Option<&Path>,
    app: Option<&str>,
    session_id: Option<&str>,
    token: &str,
) -> String {
    if token.is_empty()
        || token.chars().any(char::is_control)
        || argv.is_empty()
        || argv[0].is_empty()
        || argv.iter().any(|a| a.contains('\0'))
    {
        return String::new();
    }

    let mut parts: Vec<String> = Vec::with_capacity(6);
    parts.push(format!("pid={pid}"));
    parts.push(format!("time={time}"));
    let encoded_argv: Vec<String> = argv.iter().map(|a| encode_base64(a.as_bytes())).collect();
    parts.push(format!("argv={}", encoded_argv.join(",")));

    if let Some(dir_path) = cwd {
        let Some(dir) = dir_path.to_str() else {
            return String::new();
        };
        if !dir.is_empty() {
            if dir.chars().any(char::is_control) {
                return String::new();
            }
            parts.push(format!("cwd={}", encode_base64(dir.as_bytes())));
        }
    }
    if let Some(app_name) = app.map(sanitize_osc_token_value).filter(|s| !s.is_empty()) {
        parts.push(format!("app={app_name}"));
    }
    if let Some(sess) = session_id
        .map(sanitize_osc_token_value)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("session={sess}"));
    }

    let raw_body = parts.join(":");
    if raw_body.len().saturating_add(5 + 64) > MAX_OSC7577_BYTES {
        return String::new();
    }
    let mac = compute_osc7577_mac(&raw_body, token);
    format!("\x1b]7577;{raw_body}:mac={mac}\x1b\\")
}

/// Encode a signed `OSC 7577` clear sequence (`clear=1`) to discard prior resume metadata.
///
/// Returns an empty string if `token` is empty or contains control characters.
pub fn encode_osc7577_clear(pid: u32, time: u64, token: &str) -> String {
    if token.is_empty() || token.chars().any(char::is_control) {
        return String::new();
    }
    let raw_body = format!("pid={pid}:time={time}:clear=1");
    let mac = compute_osc7577_mac(&raw_body, token);
    format!("\x1b]7577;{raw_body}:mac={mac}\x1b\\")
}

fn push_capped(dst: &mut String, src: &str, max_bytes: usize) {
    if max_bytes == 0 || src.is_empty() {
        return;
    }
    if src.len() <= max_bytes {
        dst.push_str(src);
        return;
    }
    let mut end = max_bytes;
    while end > 0 && !src.is_char_boundary(end) {
        end -= 1;
    }
    dst.push_str(&src[..end]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Osc99PayloadKind {
    Title,
    Body,
    Close,
    ControlNoop,
    Ignore,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Osc99Field {
    bytes: Vec<u8>,
    b64_carry: Vec<u8>,
}

impl Osc99Field {
    fn len(&self) -> usize {
        self.bytes.len()
    }

    fn flush_b64_carry(&mut self, remaining: &mut usize) {
        if self.b64_carry.is_empty() {
            return;
        }
        if *remaining > 0
            && let Some(decoded) = decode_base64_bytes(&self.b64_carry)
        {
            let take = decoded.len().min(*remaining);
            self.bytes.extend_from_slice(&decoded[..take]);
            *remaining -= take;
        }
        self.b64_carry.clear();
    }

    fn append_plain(&mut self, text: &str, mut remaining: usize) {
        self.flush_b64_carry(&mut remaining);
        if remaining == 0 || text.is_empty() {
            return;
        }
        if text.len() <= remaining {
            self.bytes.extend_from_slice(text.as_bytes());
            return;
        }
        let mut end = remaining;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        self.bytes.extend_from_slice(&text.as_bytes()[..end]);
    }

    fn append_base64(&mut self, src: &[u8], remaining: usize) {
        if src.is_empty() {
            return;
        }
        if remaining == 0 {
            self.b64_carry.clear();
            return;
        }

        let mut combined = Vec::with_capacity(self.b64_carry.len() + src.len());
        combined.extend_from_slice(&self.b64_carry);
        combined.extend_from_slice(src);

        if src.contains(&b'=') {
            if let Some(decoded) = decode_base64_bytes(&combined) {
                let take = decoded.len().min(remaining);
                self.bytes.extend_from_slice(&decoded[..take]);
                self.b64_carry.clear();
            }
            return;
        }

        if !src.iter().all(|&b| b64_val(b).is_some()) {
            return;
        }

        let full_len = (combined.len() / 4) * 4;
        if full_len > 0
            && let Some(decoded) = decode_base64_bytes(&combined[..full_len])
        {
            let take = decoded.len().min(remaining);
            self.bytes.extend_from_slice(&decoded[..take]);
        }
        self.b64_carry.clear();
        self.b64_carry.extend_from_slice(&combined[full_len..]);
    }

    fn finish(mut self, mut remaining: usize, max_output_bytes: usize) -> String {
        self.flush_b64_carry(&mut remaining);
        match String::from_utf8(self.bytes) {
            Ok(s) => s,
            Err(err) => {
                let valid_up_to = err.utf8_error().valid_up_to();
                let is_truncated_tail = err.utf8_error().error_len().is_none();
                let bytes = err.into_bytes();
                if is_truncated_tail {
                    String::from_utf8(bytes[..valid_up_to].to_vec()).unwrap_or_default()
                } else {
                    let lossy = String::from_utf8_lossy(&bytes);
                    let mut out = String::new();
                    push_capped(&mut out, &lossy, max_output_bytes);
                    out
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingOsc99 {
    id: String,
    title: Osc99Field,
    body: Osc99Field,
}

impl PendingOsc99 {
    fn new(id: String) -> Self {
        Self {
            id,
            title: Osc99Field::default(),
            body: Osc99Field::default(),
        }
    }

    fn total_bytes(&self) -> usize {
        self.title.len().saturating_add(self.body.len())
    }

    fn append(&mut self, kind: Osc99PayloadKind, raw_payload: &str, base64: bool) {
        let remaining = MAX_OSC99_BYTES.saturating_sub(self.total_bytes());
        match kind {
            Osc99PayloadKind::Title => {
                if base64 {
                    self.title.append_base64(raw_payload.as_bytes(), remaining);
                } else {
                    self.title.append_plain(raw_payload, remaining);
                }
            }
            Osc99PayloadKind::Body => {
                if base64 {
                    self.body.append_base64(raw_payload.as_bytes(), remaining);
                } else {
                    self.body.append_plain(raw_payload, remaining);
                }
            }
            Osc99PayloadKind::Close | Osc99PayloadKind::ControlNoop | Osc99PayloadKind::Ignore => {}
        }
    }

    fn into_event(self) -> Option<OscEvent> {
        let remaining_after_buffers = MAX_OSC99_BYTES.saturating_sub(self.total_bytes());
        let title_max = self.title.len().saturating_add(remaining_after_buffers);
        let title_str = self.title.finish(remaining_after_buffers, title_max);
        let remaining_for_body = MAX_OSC99_BYTES.saturating_sub(title_str.len());
        let body_carry_budget = remaining_for_body.saturating_sub(self.body.len());
        let body_str = self.body.finish(body_carry_budget, remaining_for_body);

        if title_str.is_empty() && body_str.is_empty() {
            return None;
        }
        let title = if title_str.is_empty() {
            None
        } else {
            Some(title_str)
        };
        Some(OscEvent::Notification {
            title,
            body: body_str,
        })
    }
}

struct Osc99Meta {
    id: String,
    done: bool,
    payload_kind: Osc99PayloadKind,
    base64: bool,
}

fn parse_osc99_meta(meta: &str) -> Option<Osc99Meta> {
    let mut id = String::new();
    let mut done = true;
    let mut payload_kind = Osc99PayloadKind::Title;
    let mut base64 = false;

    for pair in meta.split(':') {
        let Some((key, val)) = pair.split_once('=') else {
            continue;
        };
        match key {
            "i" => {
                if val.len() > MAX_OSC99_ID_BYTES {
                    return None;
                }
                id.clear();
                id.push_str(val);
            }
            "d" => {
                done = val != "0";
            }
            "p" => {
                payload_kind = match val {
                    "" | "title" => Osc99PayloadKind::Title,
                    "body" => Osc99PayloadKind::Body,
                    "close" => Osc99PayloadKind::Close,
                    "?" | "alive" => Osc99PayloadKind::ControlNoop,
                    _ => Osc99PayloadKind::Ignore,
                };
            }
            "e" => {
                base64 = val == "1";
            }
            _ => {}
        }
    }

    Some(Osc99Meta {
        id,
        done,
        payload_kind,
        base64,
    })
}

/// Stateful raw-byte OSC parser that safely spans arbitrary chunk boundaries.
pub struct OscInterceptor {
    parser: vte::Parser,
    pending_osc99: VecDeque<PendingOsc99>,
}

impl Default for OscInterceptor {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for OscInterceptor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OscInterceptor")
            .field("pending_osc99_len", &self.pending_osc99.len())
            .finish_non_exhaustive()
    }
}

impl OscInterceptor {
    pub fn new() -> Self {
        Self {
            parser: vte::Parser::new(),
            pending_osc99: VecDeque::new(),
        }
    }

    /// Number of unfinished multi-part Kitty `OSC 99` notifications currently buffered.
    pub fn pending_osc99_count(&self) -> usize {
        self.pending_osc99.len()
    }

    /// Feed raw PTY output bytes into the parser and return any complete OSC events.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<OscEvent> {
        let mut collector = OscCollector {
            events: Vec::new(),
            pending_osc99: &mut self.pending_osc99,
        };
        self.parser.advance(&mut collector, bytes);
        collector.events
    }
}

struct OscCollector<'a> {
    events: Vec<OscEvent>,
    pending_osc99: &'a mut VecDeque<PendingOsc99>,
}

impl OscCollector<'_> {
    fn handle_osc99(&mut self, params: &[&[u8]]) {
        if params.len() < 2 {
            return;
        }
        let meta_str = String::from_utf8_lossy(params[1]);
        let Some(meta) = parse_osc99_meta(&meta_str) else {
            return;
        };

        match meta.payload_kind {
            Osc99PayloadKind::ControlNoop => return,
            Osc99PayloadKind::Close => {
                if !meta.id.is_empty()
                    && let Some(idx) = self.pending_osc99.iter().position(|p| p.id == meta.id)
                {
                    self.pending_osc99.remove(idx);
                }
                return;
            }
            Osc99PayloadKind::Title | Osc99PayloadKind::Body | Osc99PayloadKind::Ignore => {}
        }

        let raw_payload = if params.len() >= 3 {
            join_params(&params[2..])
        } else {
            String::new()
        };

        let existing_idx = self.pending_osc99.iter().position(|p| p.id == meta.id);

        if meta.done {
            let mut entry = existing_idx
                .and_then(|idx| self.pending_osc99.remove(idx))
                .unwrap_or_else(|| PendingOsc99::new(meta.id));
            entry.append(meta.payload_kind, &raw_payload, meta.base64);
            if let Some(event) = entry.into_event() {
                self.events.push(event);
            }
        } else if let Some(idx) = existing_idx {
            self.pending_osc99[idx].append(meta.payload_kind, &raw_payload, meta.base64);
        } else if meta.payload_kind != Osc99PayloadKind::Ignore {
            if self.pending_osc99.len() >= MAX_PENDING_OSC99 {
                self.pending_osc99.pop_front();
            }
            let mut entry = PendingOsc99::new(meta.id);
            entry.append(meta.payload_kind, &raw_payload, meta.base64);
            self.pending_osc99.push_back(entry);
        }
    }
}

impl vte::Perform for OscCollector<'_> {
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
                self.handle_osc99(params);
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
            b"7577" if params.len() >= 2 => {
                let raw_len: usize = params[1..]
                    .iter()
                    .map(|p| p.len())
                    .fold(params.len().saturating_sub(2), usize::saturating_add);
                if raw_len <= MAX_OSC7577_BYTES {
                    let payload = join_params(&params[1..]);
                    if let Some(resume) = parse_osc7577(&payload) {
                        self.events.push(OscEvent::Resume(resume));
                    }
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
            b"\x1b]9;Build finished\x07\x1b]99;i=1:d=1:p=body;Tests passed\x1b\\\x1b]777;notify;Agent;Need approval\x07",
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
    fn osc_99_single_and_multipart_title_body_assembly() {
        let mut osc = OscInterceptor::new();

        // Single-chunk OSC 99 with omitted `d=` and omitted `p=` defaults to final title chunk
        let single = osc.feed(b"\x1b]99;;Quick alert\x07");
        assert_eq!(
            single,
            vec![OscEvent::Notification {
                title: Some("Quick alert".into()),
                body: String::new(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // Multi-chunk `d=0` title + `d=0` body part 1 + `d=1` body part 2
        assert!(
            osc.feed(b"\x1b]99;i=build-1:d=0:p=title;Cargo \x1b\\")
                .is_empty()
        );
        assert_eq!(osc.pending_osc99_count(), 1);
        assert!(
            osc.feed(b"\x1b]99;i=build-1:d=0:p=title;Test\x1b\\")
                .is_empty()
        );
        assert!(
            osc.feed(b"\x1b]99;i=build-1:d=0:p=body;All 42 \x1b\\")
                .is_empty()
        );
        // Unknown/non-text payload type (e.g. `p=icon`) is ignored without clobbering pending state
        assert!(
            osc.feed(b"\x1b]99;i=build-1:d=0:p=icon;ignored\x1b\\")
                .is_empty()
        );
        let done = osc.feed(b"\x1b]99;i=build-1:d=1:p=body;tests passed\x1b\\");
        assert_eq!(
            done,
            vec![OscEvent::Notification {
                title: Some("Cargo Test".into()),
                body: "All 42 tests passed".into(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // Base64 encoded chunks (`e=1`) decode safely; invalid base64 does not panic
        assert!(
            osc.feed(b"\x1b]99;i=b64:d=0:p=title:e=1;QWdlbnQ=\x07")
                .is_empty()
        );
        assert!(
            osc.feed(b"\x1b]99;i=b64:d=0:p=body:e=1;!!!not-valid-base64!!!\x07")
                .is_empty()
        );
        let b64_done = osc.feed(b"\x1b]99;i=b64:d=1:p=body:e=1;UmVhZHk=\x07");
        assert_eq!(
            b64_done,
            vec![OscEvent::Notification {
                title: Some("Agent".into()),
                body: "Ready".into(),
            }]
        );

        // Finalizer with empty payload (`OSC 99;i=emptyfin:d=1`) flushes pending chunks
        assert!(osc.feed(b"\x1b]99;i=emptyfin:d=0;TitleOnly\x07").is_empty());
        let flushed = osc.feed(b"\x1b]99;i=emptyfin:d=1\x07");
        assert_eq!(
            flushed,
            vec![OscEvent::Notification {
                title: Some("TitleOnly".into()),
                body: String::new(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);
    }

    #[test]
    fn osc_99_control_packets_close_query_alive_and_final_icon() {
        let mut osc = OscInterceptor::new();

        // Start a pending notification (`d=0`)
        assert!(
            osc.feed(b"\x1b]99;i=keep:d=0:p=title;Pending\x07")
                .is_empty()
        );
        assert_eq!(osc.pending_osc99_count(), 1);

        // `p=?` and `p=alive` are pure no-ops: neither flush, cancel, nor emit
        assert!(osc.feed(b"\x1b]99;i=keep:p=?;\x07").is_empty());
        assert!(osc.feed(b"\x1b]99;i=keep:d=1:p=alive;\x07").is_empty());
        assert_eq!(osc.pending_osc99_count(), 1);

        // Final `d=1:p=icon` still flushes the buffered notification as expected
        let flushed = osc.feed(b"\x1b]99;i=keep:d=1:p=icon;ignored_bytes\x07");
        assert_eq!(
            flushed,
            vec![OscEvent::Notification {
                title: Some("Pending".into()),
                body: String::new(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // `p=close` cancels a pending partial notification without emitting any event
        assert!(
            osc.feed(b"\x1b]99;i=dropme:d=0:p=title;NeverEmit\x07")
                .is_empty()
        );
        assert_eq!(osc.pending_osc99_count(), 1);
        assert!(osc.feed(b"\x1b]99;i=dropme:p=close;\x07").is_empty());
        assert_eq!(osc.pending_osc99_count(), 0);
        // Subsequent finalizer for the cancelled ID has nothing buffered to emit
        assert!(osc.feed(b"\x1b]99;i=dropme:d=1;\x07").is_empty());

        // Overlong IDs (> MAX_OSC99_ID_BYTES) are rejected cleanly and NEVER collide with
        // a valid 128-byte ID sharing the same prefix or with each other.
        let prefix = "p".repeat(MAX_OSC99_ID_BYTES);
        let overlong_a = format!("{prefix}A");
        let overlong_b = format!("{prefix}B");
        assert!(
            osc.feed(format!("\x1b]99;i={prefix}:d=0:p=title;Exact128\x07").as_bytes())
                .is_empty()
        );
        assert_eq!(osc.pending_osc99_count(), 1);

        assert!(
            osc.feed(format!("\x1b]99;i={overlong_a}:d=0:p=body;BAD_A\x07").as_bytes())
                .is_empty()
        );
        assert!(
            osc.feed(format!("\x1b]99;i={overlong_b}:d=1:p=body;BAD_B\x07").as_bytes())
                .is_empty()
        );
        assert!(
            osc.feed(format!("\x1b]99;i={overlong_a}:p=close;\x07").as_bytes())
                .is_empty()
        );
        assert_eq!(osc.pending_osc99_count(), 1);

        let exact_done = osc.feed(format!("\x1b]99;i={prefix}:d=1:p=body;clean\x07").as_bytes());
        assert_eq!(
            exact_done,
            vec![OscEvent::Notification {
                title: Some("Exact128".into()),
                body: "clean".into(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // `p=close` with empty `i=` must be a no-op and must NOT delete anonymous pending notifications
        assert!(osc.feed(b"\x1b]99;d=0;Alpha\x07").is_empty());
        assert_eq!(osc.pending_osc99_count(), 1);
        assert!(osc.feed(b"\x1b]99;p=close;\x07").is_empty());
        assert_eq!(osc.pending_osc99_count(), 1);
        assert_eq!(
            osc.feed(b"\x1b]99;d=1;\x07"),
            vec![OscEvent::Notification {
                title: Some("Alpha".into()),
                body: String::new(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // Incremental `e=1` base64 splitting multi-byte UTF-8 across packets (`QUHD` + `qQ==` -> "AAé")
        assert!(
            osc.feed(b"\x1b]99;i=utf8split:d=0:p=body:e=1;QUHD\x07")
                .is_empty()
        );
        assert_eq!(
            osc.feed(b"\x1b]99;i=utf8split:d=1:p=body:e=1;qQ==\x07"),
            vec![OscEvent::Notification {
                title: None,
                body: "AAé".into(),
            }]
        );

        // Non-4-byte-aligned base64 split (`QUH` + `DqQ==` -> "AAé") and independently padded chunks
        assert!(
            osc.feed(b"\x1b]99;i=unaligned:d=0:p=title:e=1;SGVsbG8=\x07")
                .is_empty()
        );
        assert!(
            osc.feed(b"\x1b]99;i=unaligned:d=0:p=title:e=1;IQ==\x07")
                .is_empty()
        );
        assert!(
            osc.feed(b"\x1b]99;i=unaligned:d=0:p=body:e=1;QUH\x07")
                .is_empty()
        );
        assert_eq!(
            osc.feed(b"\x1b]99;i=unaligned:d=1:p=body:e=1;DqQ==\x07"),
            vec![OscEvent::Notification {
                title: Some("Hello!".into()),
                body: "AAé".into(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);
    }

    #[test]
    fn osc_99_interleaved_ids_and_bounded_memory_caps() {
        let mut osc = OscInterceptor::new();

        // Interleave two IDs and complete them in reverse order
        assert!(osc.feed(b"\x1b]99;i=a:d=0:p=title;Alpha\x07").is_empty());
        assert!(osc.feed(b"\x1b]99;i=b:d=0:p=title;Beta\x07").is_empty());
        assert!(osc.feed(b"\x1b]99;i=a:d=0:p=body;first\x07").is_empty());
        let done_b = osc.feed(b"\x1b]99;i=b:d=1:p=body;second\x07");
        assert_eq!(
            done_b,
            vec![OscEvent::Notification {
                title: Some("Beta".into()),
                body: "second".into(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 1);

        let done_a = osc.feed(b"\x1b]99;i=a:d=1:p=body; done\x07");
        assert_eq!(
            done_a,
            vec![OscEvent::Notification {
                title: Some("Alpha".into()),
                body: "first done".into(),
            }]
        );
        assert_eq!(osc.pending_osc99_count(), 0);

        // Exceed MAX_PENDING_OSC99 -> oldest entries evicted, pending count strictly bounded
        for idx in 0..(MAX_PENDING_OSC99 + 10) {
            let seq = format!("\x1b]99;i=id-{idx}:d=0:p=title;T{idx}\x07");
            assert!(osc.feed(seq.as_bytes()).is_empty());
            assert!(osc.pending_osc99_count() <= MAX_PENDING_OSC99);
        }
        assert_eq!(osc.pending_osc99_count(), MAX_PENDING_OSC99);

        // Oldest ID (`id-0`) was evicted; finalizing it with empty payload emits nothing
        assert!(osc.feed(b"\x1b]99;i=id-0:d=1;\x07").is_empty());
        // Most recent ID (`id-25`) survived and completes with its buffered title
        let newest_idx = MAX_PENDING_OSC99 + 9;
        let newest_done =
            osc.feed(format!("\x1b]99;i=id-{newest_idx}:d=1:p=body;ok\x07").as_bytes());
        assert_eq!(
            newest_done,
            vec![OscEvent::Notification {
                title: Some(format!("T{newest_idx}")),
                body: "ok".into(),
            }]
        );

        // Per-notification byte cap enforcement (including multi-byte UTF-8 boundary safety)
        let mut big_osc = OscInterceptor::new();
        let multibyte_chunk = "é".repeat(500); // 1000 bytes each
        for _ in 0..10 {
            let seq = format!("\x1b]99;i=big:d=0:p=body;{multibyte_chunk}\x07");
            assert!(big_osc.feed(seq.as_bytes()).is_empty());
        }
        let events = big_osc.feed(b"\x1b]99;i=big:d=1:p=body;tail\x07");
        assert_eq!(events.len(), 1);
        match &events[0] {
            OscEvent::Notification { title, body } => {
                assert_eq!(title, &None);
                assert!(body.len() <= MAX_OSC99_BYTES);
                assert!(body.len() >= MAX_OSC99_BYTES - 4);
                assert!(body.chars().all(|c| c == 'é'));
            }
            other => panic!("expected Notification, got {other:?}"),
        }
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

    #[test]
    fn sha256_nist_fips_180_4_test_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // 56-byte boundary (forces second 64-byte padding block)
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        // 112-byte multi-block message
        assert_eq!(
            sha256_hex(
                b"abcdefghbcdefghicdefghijdefghijkefghijklfghijklmghijklmnhijklmnoijklmnopjklmnopqklmnopqrlmnopqrsmnopqrstnopqrstu"
            ),
            "cf5b16a778af8380036ce59e7b0492370b249b11e8f07a51afac45037afee9d1"
        );
    }

    #[test]
    fn osc7577_mac_verification_constant_time_and_strict() {
        let body = "pid=42:time=1700000000:argv=Y2xhdWRl";
        let token = "super-secret-token-32bytes";
        let valid_mac = sha256_hex(format!("{body}:{token}").as_bytes());

        assert!(verify_osc7577_mac(body, &valid_mac, token));
        assert!(!verify_osc7577_mac(body, &valid_mac, "wrong-token"));
        assert!(!verify_osc7577_mac(body, &valid_mac, ""));
        assert!(!verify_osc7577_mac(
            "pid=43:time=1700000000:argv=Y2xhdWRl",
            &valid_mac,
            token
        ));
        assert!(!verify_osc7577_mac(
            body,
            &valid_mac.to_ascii_uppercase(),
            token
        ));
        assert!(!verify_osc7577_mac(body, &valid_mac[..63], token));
        assert!(!verify_osc7577_mac(body, "", token));
    }

    #[test]
    fn encode_osc7501_roundtrip_and_sanitization() {
        let status = Osc7501Status {
            state: Some(AgentState::Blocked),
            clear: false,
            id: Some("task-7".into()),
            kind: Some(AttentionKind::Permission),
            progress: Some(75),
            app: Some("claude".into()),
            title: Some("Build: step; 1=ok".into()),
            msg: Some("Allow `rm -rf ./tmp`?\nLine 2\tindented".into()),
        };
        let wire = encode_osc7501(&status);
        assert!(wire.starts_with("\x1b]7501;"));
        assert!(wire.ends_with("\x1b\\"));

        let mut osc = OscInterceptor::new();
        let events = osc.feed(wire.as_bytes());
        assert_eq!(events, vec![OscEvent::AgentStatus(status)]);

        // Clear status round-trips cleanly
        let clear_status = Osc7501Status {
            clear: true,
            ..Default::default()
        };
        let clear_wire = encode_osc7501(&clear_status);
        assert_eq!(
            osc.feed(clear_wire.as_bytes()),
            vec![OscEvent::AgentStatus(clear_status)]
        );

        // Empty status emits nothing
        assert!(encode_osc7501(&Osc7501Status::default()).is_empty());

        // Control chars and delimiters are sanitized so they cannot inject keys or escape OSC
        let dirty = Osc7501Status {
            state: Some(AgentState::Working),
            app: Some("claude:state=error;foo=bar\x07\x1b".into()),
            msg: Some("safe\x07\x1b]0;pwn\x00text".into()),
            ..Default::default()
        };
        let dirty_wire = encode_osc7501(&dirty);
        assert!(!dirty_wire.contains('\x07'));
        assert!(!dirty_wire.contains('\0'));
        let parsed = osc.feed(dirty_wire.as_bytes());
        assert_eq!(parsed.len(), 1);
        match &parsed[0] {
            OscEvent::AgentStatus(s) => {
                assert_eq!(s.state, Some(AgentState::Working));
                assert_eq!(s.app.as_deref(), Some("claudestateerrorfoobar"));
                assert_eq!(s.msg.as_deref(), Some("safe]0;pwntext"));
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn encode_osc7577_and_clear_roundtrip_and_strict_parsing() {
        let token = "0123456789abcdef0123456789abcdef";
        let cwd = Path::new("/tmp/my project/sub;dir");
        let argv = ["claude", "--resume", "sess 123; echo pwn", ""];
        let wire = encode_osc7577(
            9876,
            1_700_000_123,
            &argv,
            Some(cwd),
            Some("claude"),
            Some("sess-123"),
            token,
        );
        assert!(wire.starts_with("\x1b]7577;"));
        assert!(wire.ends_with("\x1b\\"));

        // Feed byte-by-byte to verify arbitrary chunk splitting
        let mut osc = OscInterceptor::new();
        let mut events = Vec::new();
        for &b in wire.as_bytes() {
            events.extend(osc.feed(&[b]));
        }
        assert_eq!(events.len(), 1);
        let OscEvent::Resume(payload) = &events[0] else {
            panic!("expected OscEvent::Resume, got {:?}", events[0]);
        };
        assert_eq!(payload.pid, Some(9876));
        assert_eq!(payload.time, 1_700_000_123);
        assert_eq!(
            payload.argv,
            vec!["claude", "--resume", "sess 123; echo pwn", ""]
        );
        assert_eq!(payload.cwd, Some(cwd.to_path_buf()));
        assert!(!payload.clear);
        assert_eq!(payload.app.as_deref(), Some("claude"));
        assert_eq!(payload.session_id.as_deref(), Some("sess-123"));
        assert!(verify_osc7577_mac(&payload.raw_body, &payload.mac, token));

        // Clear encoder round-trips cleanly
        let clear_wire = encode_osc7577_clear(9876, 1_700_000_130, token);
        let clear_events = osc.feed(clear_wire.as_bytes());
        assert_eq!(clear_events.len(), 1);
        let OscEvent::Resume(clear_payload) = &clear_events[0] else {
            panic!("expected clear Resume event");
        };
        assert!(clear_payload.clear);
        assert_eq!(clear_payload.pid, Some(9876));
        assert_eq!(clear_payload.time, 1_700_000_130);
        assert!(verify_osc7577_mac(
            &clear_payload.raw_body,
            &clear_payload.mac,
            token
        ));

        // Encoder rejects empty token, control chars in token/cwd, empty argv, NUL in argv
        assert!(encode_osc7577(1, 100, &["sh"], None, None, None, "").is_empty());
        assert!(encode_osc7577(1, 100, &["sh"], None, None, None, "bad\x07tok").is_empty());
        assert!(encode_osc7577(1, 100, &[], None, None, None, token).is_empty());
        assert!(encode_osc7577(1, 100, &[""], None, None, None, token).is_empty());
        assert!(encode_osc7577(1, 100, &["sh", "a\0b"], None, None, None, token).is_empty());
        assert!(
            encode_osc7577(
                1,
                100,
                &["sh"],
                Some(Path::new("/tmp/\x1b")),
                None,
                None,
                token
            )
            .is_empty()
        );
        assert!(encode_osc7577_clear(1, 100, "").is_empty());
        assert!(encode_osc7577_clear(1, 100, "tok\n").is_empty());

        // Control chars & delimiters in app/session_id are sanitized
        let san_wire = encode_osc7577(
            1,
            100,
            &["claude"],
            None,
            Some("claude:mac=evil\x07"),
            Some("id;1=2\x1b"),
            token,
        );
        assert!(!san_wire.contains('\x07'));
        let san_events = osc.feed(san_wire.as_bytes());
        assert_eq!(san_events.len(), 1);
        let OscEvent::Resume(san_payload) = &san_events[0] else {
            panic!("expected sanitized Resume event");
        };
        assert_eq!(san_payload.app.as_deref(), Some("claudemacevil"));
        assert_eq!(san_payload.session_id.as_deref(), Some("id12"));
        assert!(verify_osc7577_mac(
            &san_payload.raw_body,
            &san_payload.mac,
            token
        ));

        // Parser rejects missing mac, non-final mac, duplicate mac, missing time, invalid base64
        let fake_mac = "a".repeat(64);
        assert!(
            osc.feed(b"\x1b]7577;time=100:argv=Y2xhdWRl\x1b\\")
                .is_empty()
        );
        assert!(
            osc.feed(format!("\x1b]7577;time=100:mac={fake_mac}:clear=1\x1b\\").as_bytes())
                .is_empty()
        );
        assert!(
            osc.feed(format!("\x1b]7577;time=100:mac={fake_mac}:mac={fake_mac}\x1b\\").as_bytes())
                .is_empty()
        );
        assert!(
            osc.feed(format!("\x1b]7577;argv=Y2xhdWRl:mac={fake_mac}\x1b\\").as_bytes())
                .is_empty()
        );
        assert!(
            osc.feed(
                format!("\x1b]7577;time=100:argv=!!!notb64!!!:mac={fake_mac}\x1b\\").as_bytes()
            )
            .is_empty()
        );

        // Oversized OSC 7577 payloads (> MAX_OSC7577_BYTES) are rejected before parsing/MAC
        let huge_arg = "A".repeat(MAX_OSC7577_BYTES + 128);
        assert!(
            osc.feed(format!("\x1b]7577;time=100:argv={huge_arg}:mac={fake_mac}\x1b\\").as_bytes())
                .is_empty()
        );
        assert!(
            encode_osc7577(1, 100, &[&huge_arg], None, None, None, token).is_empty(),
            "encoder must reject payloads exceeding MAX_OSC7577_BYTES"
        );

        // Non-UTF-8 cwd is rejected explicitly rather than silently omitted
        #[cfg(unix)]
        {
            use std::ffi::OsStr;
            use std::os::unix::ffi::OsStrExt;
            let non_utf8 = Path::new(OsStr::from_bytes(b"/tmp/\xff\xfe/proj"));
            assert!(
                encode_osc7577(1, 100, &["claude"], Some(non_utf8), None, None, token).is_empty(),
                "non-UTF-8 cwd must be rejected rather than silently dropped"
            );
        }
    }
}
