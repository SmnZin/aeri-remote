use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    #[serde(default)]
    pub index: usize,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub duration: Option<u32>,
}

/// Wire snapshot emitted by `ytm-rs` / Aeri v0.5.0 (`src/remote.rs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub cover_url: Option<String>,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub liked: bool,
    #[serde(default)]
    pub disliked: bool,
    #[serde(default)]
    pub repeat: RepeatMode,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub position: u64,
    #[serde(default)]
    pub duration: u64,
    #[serde(default)]
    pub up_next: Vec<QueueItem>,
}

fn default_volume() -> f32 {
    1.0
}

/// Envelope pushed to phone clients over `/ws` and returned by `GET /api/state`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BridgeEvent {
    pub connected: bool,
    pub state: Option<Snapshot>,
}

impl BridgeEvent {
    pub fn disconnected() -> Self {
        Self {
            connected: false,
            state: None,
        }
    }

    pub fn connected(snap: Snapshot) -> Self {
        Self {
            connected: true,
            state: Some(snap),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self)
            .unwrap_or_else(|_| r#"{"connected":false,"state":null}"#.to_owned())
    }
}

fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Extract an 11-character YouTube video ID from a raw ID or YouTube / YouTube Music URL.
pub fn extract_video_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if is_valid_video_id(trimmed) {
        return Some(trimmed.to_owned());
    }

    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);

    let (authority, rest) = without_scheme.split_once('/')?;
    let host = authority
        .split('@')
        .next_back()
        .unwrap_or(authority)
        .split(':')
        .next()
        .unwrap_or(authority)
        .to_ascii_lowercase();

    let is_youtube_host = host == "youtu.be"
        || host == "youtube.com"
        || host.ends_with(".youtube.com")
        || host == "youtube-nocookie.com"
        || host.ends_with(".youtube-nocookie.com");

    if !is_youtube_host {
        return None;
    }

    let (path, query_and_frag) = match rest.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rest, None),
    };
    let path = path.split('#').next().unwrap_or(path);

    if host == "youtu.be" {
        let candidate = path.trim_matches('/').split('/').next()?;
        return is_valid_video_id(candidate).then(|| candidate.to_owned());
    }

    if let Some(q) = query_and_frag {
        let query = q.split('#').next().unwrap_or(q);
        for pair in query.split('&') {
            if let Some(val) = pair.strip_prefix("v=") {
                let candidate = val.trim();
                if is_valid_video_id(candidate) {
                    return Some(candidate.to_owned());
                }
            }
        }
    }

    let mut segments = path.trim_matches('/').split('/');
    if let (Some(prefix), Some(candidate)) = (segments.next(), segments.next()) {
        if matches!(prefix, "shorts" | "embed" | "live" | "v") && is_valid_video_id(candidate) {
            return Some(candidate.to_owned());
        }
    }

    None
}

fn optional_id_field(v: &Value) -> Result<Option<String>, ()> {
    match v.get("id") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

/// Validates and normalizes an incoming client command JSON string into the exact wire format
/// accepted by `ytm-rs` / Aeri v0.5.0. Returns `None` if invalid.
pub fn validate_and_normalize_cmd(raw: &str) -> Option<String> {
    if raw.len() > 4096 {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let cmd = v.get("cmd")?.as_str()?;
    let value = v.get("value");

    let normalized = match cmd {
        "toggle" | "next" | "prev" | "volume_up" | "volume_down" | "shuffle" => {
            json!({ "cmd": cmd })
        }
        "restart" => json!({ "cmd": "seek", "value": 0 }),
        "set_volume" => {
            let n = value?.as_f64()?;
            if !n.is_finite() {
                return None;
            }
            let clamped = n.clamp(0.0, 1.0);
            json!({ "cmd": "set_volume", "value": clamped })
        }
        "like" | "dislike" => match value {
            None | Some(Value::Null) => json!({ "cmd": cmd }),
            Some(v) => json!({ "cmd": cmd, "value": v.as_bool()? }),
        },
        "repeat" => match value {
            None | Some(Value::Null) => json!({ "cmd": "repeat" }),
            Some(v) => {
                let mode = v.as_str()?;
                if !matches!(mode, "off" | "all" | "one") {
                    return None;
                }
                json!({ "cmd": "repeat", "value": mode })
            }
        },
        "jump" | "remove" => {
            let index = value?.as_u64()?;
            match optional_id_field(&v).ok()? {
                Some(id) => json!({ "cmd": cmd, "value": index, "id": id }),
                None => json!({ "cmd": cmd, "value": index }),
            }
        }
        "seek" => {
            let secs = value?.as_f64()?;
            if !secs.is_finite() || secs < 0.0 || secs > 86_400.0 * 7.0 {
                return None;
            }
            json!({ "cmd": "seek", "value": secs })
        }
        "enqueue" => {
            let input = value?.as_str()?;
            let id = extract_video_id(input)?;
            let next = match v.get("next") {
                None | Some(Value::Null) => false,
                Some(n) => n.as_bool()?,
            };
            json!({ "cmd": "enqueue", "value": id, "next": next })
        }
        "move" => {
            let from = value?.as_u64()?;
            let to = v.get("to")?.as_u64()?;
            match optional_id_field(&v).ok()? {
                Some(id) => json!({ "cmd": "move", "value": from, "to": to, "id": id }),
                None => json!({ "cmd": "move", "value": from, "to": to }),
            }
        }
        _ => return None,
    };

    serde_json::to_string(&normalized).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(raw: &str) -> Option<Value> {
        validate_and_normalize_cmd(raw).map(|s| serde_json::from_str(&s).unwrap())
    }

    #[test]
    fn simple_commands_normalize() {
        for cmd in [
            "toggle",
            "next",
            "prev",
            "volume_up",
            "volume_down",
            "shuffle",
        ] {
            let raw = format!(r#"{{"cmd":"{cmd}"}}"#);
            assert_eq!(parse(&raw), Some(json!({ "cmd": cmd })));
        }
        assert_eq!(
            parse(r#"{"cmd":"restart"}"#),
            Some(json!({ "cmd": "seek", "value": 0 }))
        );
    }

    #[test]
    fn parameter_commands_normalize() {
        assert_eq!(
            parse(r#"{"cmd":"set_volume","value":0.42}"#),
            Some(json!({ "cmd": "set_volume", "value": 0.42 }))
        );
        assert_eq!(
            parse(r#"{"cmd":"set_volume","value":1.5}"#),
            Some(json!({ "cmd": "set_volume", "value": 1.0 }))
        );
        assert_eq!(
            parse(r#"{"cmd":"set_volume","value":-0.2}"#),
            Some(json!({ "cmd": "set_volume", "value": 0.0 }))
        );
        assert_eq!(parse(r#"{"cmd":"like"}"#), Some(json!({ "cmd": "like" })));
        assert_eq!(
            parse(r#"{"cmd":"like","value":true}"#),
            Some(json!({ "cmd": "like", "value": true }))
        );
        assert_eq!(
            parse(r#"{"cmd":"dislike","value":false}"#),
            Some(json!({ "cmd": "dislike", "value": false }))
        );
        assert_eq!(
            parse(r#"{"cmd":"repeat"}"#),
            Some(json!({ "cmd": "repeat" }))
        );
        assert_eq!(
            parse(r#"{"cmd":"repeat","value":"one"}"#),
            Some(json!({ "cmd": "repeat", "value": "one" }))
        );
        assert_eq!(
            parse(r#"{"cmd":"jump","value":3,"id":"dQw4w9WgXcQ"}"#),
            Some(json!({ "cmd": "jump", "value": 3, "id": "dQw4w9WgXcQ" }))
        );
        assert_eq!(
            parse(r#"{"cmd":"remove","value":4}"#),
            Some(json!({ "cmd": "remove", "value": 4 }))
        );
        assert_eq!(
            parse(r#"{"cmd":"move","value":5,"to":2,"id":"abc"}"#),
            Some(json!({ "cmd": "move", "value": 5, "to": 2, "id": "abc" }))
        );
        assert_eq!(
            parse(r#"{"cmd":"seek","value":12.5}"#),
            Some(json!({ "cmd": "seek", "value": 12.5 }))
        );
    }

    #[test]
    fn enqueue_extracts_ids_from_urls() {
        assert_eq!(
            extract_video_id("dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVM")
                .as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?si=abc&v=dQw4w9WgXcQ").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ?t=42").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            extract_video_id("https://youtube.com/shorts/dQw4w9WgXcQ?feature=share").as_deref(),
            Some("dQw4w9WgXcQ")
        );
        assert_eq!(
            parse(
                r#"{"cmd":"enqueue","value":"https://music.youtube.com/watch?v=dQw4w9WgXcQ","next":true}"#
            ),
            Some(json!({ "cmd": "enqueue", "value": "dQw4w9WgXcQ", "next": true }))
        );
        assert_eq!(
            parse(r#"{"cmd":"enqueue","value":"dQw4w9WgXcQ"}"#),
            Some(json!({ "cmd": "enqueue", "value": "dQw4w9WgXcQ", "next": false }))
        );
    }

    #[test]
    fn invalid_commands_are_rejected() {
        for bad in [
            "",
            "not json",
            "{}",
            r#"{"cmd":"fly"}"#,
            r#"{"cmd":"set_volume"}"#,
            r#"{"cmd":"set_volume","value":"loud"}"#,
            r#"{"cmd":"like","value":"yes"}"#,
            r#"{"cmd":"repeat","value":"two"}"#,
            r#"{"cmd":"seek","value":-1}"#,
            r#"{"cmd":"seek","value":1e300}"#,
            r#"{"cmd":"jump","value":-1}"#,
            r#"{"cmd":"jump","value":1,"id":5}"#,
            r#"{"cmd":"move","value":2}"#,
            r#"{"cmd":"enqueue","value":"https://evil.example/watch?v=dQw4w9WgXcQ"}"#,
            r#"{"cmd":"enqueue","value":"short"}"#,
            r#"{"cmd":"enqueue","value":"dQw4w9WgXcQ","next":"yes"}"#,
        ] {
            assert_eq!(validate_and_normalize_cmd(bad), None, "{bad}");
        }
    }

    #[test]
    fn snapshot_deserializes_from_ytm_rs_wire_json() {
        let wire = r#"{
            "id": "dQw4w9WgXcQ",
            "index": 2,
            "title": "Song",
            "artist": "Artist",
            "album": null,
            "cover_url": "https://example.com/art.jpg",
            "playing": true,
            "liked": false,
            "disliked": false,
            "repeat": "all",
            "shuffle": true,
            "volume": 0.75,
            "position": 42,
            "duration": 180,
            "up_next": [
                {"index": 3, "id": "abc", "title": "Next", "artist": "B", "cover_url": null, "duration": 210}
            ]
        }"#;
        let snap: Snapshot = serde_json::from_str(wire).unwrap();
        assert_eq!(snap.id.as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(snap.repeat, RepeatMode::All);
        assert!(snap.playing);
        assert!(snap.shuffle);
        assert_eq!(snap.up_next.len(), 1);
        assert_eq!(snap.up_next[0].index, 3);
    }
}
